use std::hint::black_box;

use crate::{bench::measure, csv::Csv, pattern::xorshift, perf::Group};

/// Any nonzero value works; zero would make xorshift return 0 forever.
const SEED: u64 = 0x9E3779B97F4A9C13;

/// Thresholds to sweep; `x < t` is true for t of the 256 byte values.
const THRESHOLDS: [u8; 9] = [0, 32, 64, 96, 128, 160, 192, 224, 255];

/// Sums the bytes below a threshold, sweeping the threshold so the `if` is taken
/// from 0% to ~100% of the time, over the same bytes in random and sorted order.
///
/// Random order gives the predictor no pattern, so a real branch mispredicts most
/// near 50% taken; sorted order flips the outcome once, so it almost never does.
/// The cmov version has no data-dependent branch, so order should not matter.
pub fn run(
    group: &Group,
    size_mib: usize,
    warmup: usize,
    reps: usize,
    csv: &mut Csv,
) -> Result<(), String> {
    // u8 elements, so bytes and elements are the same count.
    let n = size_mib * 1024 * 1024;
    let mut random = vec![0u8; n];
    fill_data(&mut random, SEED);
    let mut sorted = random.clone();
    sorted.sort_unstable();

    // Index of a counter in the group, so rows can show just the relevant ones.
    let idx = |name: &str| group.names.iter().position(|n| n == name);
    let (cyc, brm) = (idx("cycles"), idx("branch-misses"));
    let per_elem = |c: &[u64], i: Option<usize>| i.map_or(f64::NAN, |i| c[i] as f64 / n as f64);

    println!("branch: {size_mib} MiB u8, warmup {warmup}, reps {reps}; per element");
    csv.header(&["order", "kernel", "taken_pct"], &group.names)?;

    for (order, data) in [("random", &random), ("sorted", &sorted)] {
        println!();
        println!("  order: {order}");
        println!(
            "  {:>7} | {:>7} {:>8} | {:>7} {:>8}",
            "", "cmov", "", "branchy", ""
        );
        println!(
            "  {:>7} | {:>7} {:>8} | {:>7} {:>8}",
            "taken%", "cycles", "br-miss", "cycles", "br-miss"
        );

        for t in THRESHOLDS {
            // black_box(t) keeps the compiler from specializing the loop per constant.
            let cmov = measure(warmup, reps, group, || {
                sum_below_cmov(black_box(data), black_box(t))
            })?;
            let branchy = measure(warmup, reps, group, || {
                sum_below_branchy(black_box(data), black_box(t))
            })?;
            let pct = t as f64 / 256.0 * 100.0;
            for (kernel, st) in [("cmov", &cmov), ("branchy", &branchy)] {
                let keys = [order.to_string(), kernel.to_string(), pct.to_string()];
                csv.measurement(&keys, st, n as f64)?;
            }

            println!(
                "  {:>7.1} | {:>7.3} {:>8.4} | {:>7.3} {:>8.4}",
                t as f64 / 256.0 * 100.0,
                per_elem(&cmov.counters, cyc),
                per_elem(&cmov.counters, brm),
                per_elem(&branchy.counters, cyc),
                per_elem(&branchy.counters, brm),
            );
        }
    }

    Ok(())
}

/// Fills `v` with uniformly random bytes from a seeded xorshift stream.
fn fill_data(v: &mut [u8], seed: u64) {
    let mut s = seed;

    for item in v {
        *item = xorshift(&mut s) as u8;
    }
}

/// Sum of the elements of `data` that are below `t`. The compiler turns the `if`
/// into a conditional move, so no branch depends on the data.
fn sum_below_cmov(data: &[u8], t: u8) -> u64 {
    let mut sum = 0u64;
    for &x in data {
        if x < t {
            sum += x as u64;
        }
    }
    sum
}

/// Same sum, but `black_box` in the taken arm cannot be executed speculatively,
/// so the compiler must keep a real conditional jump on `x < t`.
fn sum_below_branchy(data: &[u8], t: u8) -> u64 {
    let mut sum = 0u64;
    for &x in data {
        if x < t {
            sum += black_box(x) as u64;
        }
    }
    sum
}
