use std::hint::black_box;

use crate::{
    bench::measure,
    cli::Pages,
    csv::Csv,
    mem::{anon_huge_kib, Buf},
    pattern::xorshift,
    perf::Group,
};

/// Any nonzero value works; zero would make xorshift return 0 forever.
const SEED: u64 = 0x9E3779B97F4A7C15;

/// Pointer chase over a random single-cycle chain, sweeping the chain size
/// from 16 KiB up to `size_mib` MiB, doubling each step.
///
/// Each load's address is the result of the previous load, so loads cannot
/// overlap: ns/step is the latency of one access at that working-set size.
pub fn run(
    group: &Group,
    size_mib: usize,
    warmup: usize,
    reps: usize,
    pages: Pages,
    csv: &mut Csv,
) -> Result<(), String> {
    let slot = std::mem::size_of::<u32>();
    let max_bytes = size_mib * 1024 * 1024;

    println!(
        "chase: 16 KiB .. {size_mib} MiB, pages {pages:?}, warmup {warmup}, reps {reps}; counters are per step"
    );
    print!("  {:>9} {:>10} {:>9}", "size", "ns/step", "hugeKiB");
    group.names.iter().for_each(|name| print!(" {name:>13}"));
    println!();
    csv.header(&["pages", "bytes", "huge_kib"], &group.names)?;

    let mut bytes = 16 * 1024;
    while bytes <= max_bytes {
        let n = bytes / slot;
        let mut buf = Buf::new(n, pages)?;
        fill_chain(buf.as_mut_slice(), SEED);
        let huge_kib = anon_huge_kib().unwrap_or(0);
        // At least 2^20 steps so small chains still run ~1 ms or more, enough to time.
        let steps = n.max(1 << 20);

        let kernel = || chase(black_box(buf.as_slice()), steps);
        let s = measure(warmup, reps, group, kernel)?;
        let keys = [format!("{pages:?}"), bytes.to_string(), huge_kib.to_string()];
        csv.measurement(&keys, &s, steps as f64)?;

        let size = if bytes < 1024 * 1024 {
            format!("{} KiB", bytes / 1024)
        } else {
            format!("{} MiB", bytes / (1024 * 1024))
        };
        print!(
            "  {:>9} {:>10.3} {:>9}",
            size,
            s.median.as_secs_f64() * 1e9 / steps as f64,
            huge_kib
        );
        s.counters
            .iter()
            .for_each(|&v| print!(" {:>13.4}", v as f64 / steps as f64));
        println!();

        bytes *= 2;
    }
    Ok(())
}

fn chase(next: &[u32], steps: usize) -> u32 {
    let mut curr = 0;
    for _ in 0..steps {
        curr = next[curr as usize];
    }
    curr
}

fn fill_chain(v: &mut [u32], seed: u64) {
    for (i, x) in v.iter_mut().enumerate() {
        *x = i as u32;
    }
    let mut s = seed;

    for i in (1..v.len()).rev() {
        let j = xorshift(&mut s) as usize % i;
        v.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_is_single_cycle() {
        let mut v = [0u32; 1000];
        let seed = 2;

        fill_chain(&mut v, seed);
        let mut visited = vec![false; v.len()];
        let mut curr = 0;

        for _ in 0..v.len() {
            visited[curr] = true;
            curr = v[curr] as usize;
        }

        assert_eq!(visited.iter().filter(|&&v| !v).count(), 0);
    }
}
