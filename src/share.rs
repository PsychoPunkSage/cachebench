use crate::{
    bench::{measure, Stats},
    cpu::{pin, same_type_cpus},
    csv::Csv,
    perf::Group,
};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Both counters in one 64-byte line.
#[repr(C, align(64))]
struct Shared {
    a: AtomicU64,
    b: AtomicU64,
}

/// One counter alone in a 64-byte line.
#[repr(C, align(64))]
struct Line(AtomicU64);

/// Two counters on separate lines, so writing one never touches the other's line.
#[repr(C)]
struct Padded {
    a: Line,
    b: Line,
}

/// False sharing: the main thread times `iters` increments of its own counter
/// while a partner thread, pinned to another core of the same type, keeps
/// incrementing a different counter. Only the main thread is timed and counted.
pub fn run(
    group: &Group,
    iters: u64,
    main_cpu: usize,
    warmup: usize,
    reps: usize,
    csv: &mut Csv,
) -> Result<(), String> {
    // Same core type as main, so the two cores differ only in position, not design.
    let partner = same_type_cpus(main_cpu)?
        .into_iter()
        .find(|&c| c != main_cpu)
        .ok_or("no other core of same type")?;

    let shared = Shared {
        a: AtomicU64::new(0),
        b: AtomicU64::new(0),
    };
    let padded = Padded {
        a: Line(AtomicU64::new(0)),
        b: Line(AtomicU64::new(0)),
    };

    // Index of a counter in the group, so rows can show just the relevant ones.
    let idx = |name: &str| group.names.iter().position(|n| n == name);
    let (cyc, l1d) = (idx("cycles"), idx("l1d-misses"));
    let per_inc = |c: &[u64], i: Option<usize>| i.map_or(f64::NAN, |i| c[i] as f64 / iters as f64);

    println!(
        "share: main cpu {main_cpu}, partner cpu {partner}, iters {iters}, warmup {warmup}, reps {reps}; per increment"
    );
    println!(
        "  {:>7} {:>8} {:>8} {:>11}",
        "layout", "ns", "cycles", "l1d-misses"
    );
    csv.header(&["layout"], &group.names)?;

    // Same threads, loop and timing for both rows; only the addresses of a and b differ.
    for (layout, a, b) in [
        ("shared", &shared.a, &shared.b),
        ("padded", &padded.a.0, &padded.b.0),
    ] {
        let s = contend(a, b, partner, group, iters, warmup, reps)?;
        csv.measurement(&[layout.to_string()], &s, iters as f64)?;
        println!(
            "  {:>7} {:>8.3} {:>8.2} {:>11.4}",
            layout,
            s.median.as_secs_f64() * 1e9 / iters as f64,
            per_inc(&s.counters, cyc),
            per_inc(&s.counters, l1d),
        );
    }
    Ok(())
}

/// Times `iters` writes to `a` on this thread while a partner pinned to
/// `partner` keeps writing `b`. Only this thread is timed and counted.
fn contend(
    a: &AtomicU64,
    b: &AtomicU64,
    partner: usize,
    group: &Group,
    iters: u64,
    warmup: usize,
    reps: usize,
) -> Result<Stats, String> {
    let stop = AtomicBool::new(false); // main -> partner: timing is done, exit.
    let ready = AtomicBool::new(false); // partner -> main: pinned and about to write.

    // Scoped threads may borrow locals (`b`, `stop`, `ready`): the scope
    // joins every thread it spawned before returning, on every path, even panics.
    std::thread::scope(|scope| {
        // Partner: pin, signal ready, then write `b` until told to stop.
        scope.spawn(|| {
            // Can't `?` out of a thread; a panic here propagates when the scope joins.
            pin(partner).expect("pin partner");
            ready.store(true, Relaxed);
            // Check `stop` once per 1000 writes, so the check costs ~nothing.
            while !stop.load(Relaxed) {
                bump(b, 1000);
            }
        });

        // Don't start timing until the partner is actually writing.
        while !ready.load(Relaxed) {
            std::hint::spin_loop(); // x86 `pause`: cheaper busy-wait, quick wake-up.
        }
        let r = measure(warmup, reps, group, || bump(a, iters));
        stop.store(true, Relaxed); // After measure, so the partner runs through every rep.
        r // Last expression: returned out of the scope after the partner has exited.
    })
}

/// Adds 1 to `c`, `iters` times.
///
/// Each counter has a single writer, so a plain load + store is enough (no `lock`
/// prefix, unlike `fetch_add`); `Relaxed` because the counters are independent.
fn bump(c: &AtomicU64, iters: u64) {
    for _ in 0..iters {
        c.store(c.load(Relaxed) + 1, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        let shared = Shared {
            a: AtomicU64::new(0),
            b: AtomicU64::new(1),
        };
        let line_no_a = &shared.a as *const _ as usize / 64;
        let line_no_b = &shared.b as *const _ as usize / 64;
        assert_eq!(line_no_a, line_no_b);

        let padded = Padded {
            a: Line(AtomicU64::new(0)),
            b: Line(AtomicU64::new(1)),
        };
        let line_no_a = &padded.a as *const _ as usize / 64;
        let line_no_b = &padded.b as *const _ as usize / 64;
        assert_ne!(line_no_a, line_no_b);

        assert_eq!(std::mem::size_of_val(&shared), 64);
        assert_eq!(std::mem::size_of_val(&padded), 128);
    }
}
