use std::hint::black_box;

use crate::{pattern::xorshift, perf::Group, bench::measure};

/// Any nonzero value works; zero would make xorshift return 0 forever.
const SEED: u64 = 0x9E3779B97F4A7C15;

/// Pointer chase over a random single-cycle chain, sweeping the chain size
/// from 16 KiB up to `size_mib` MiB, doubling each step.
///
/// Each load's address is the result of the previous load, so loads cannot
/// overlap: ns/step is the latency of one access at that working-set size.
pub fn run(group: &Group, size_mib: usize, warmup: usize, reps: usize) -> Result<(), String> {
    let slot = std::mem::size_of::<u32>();
    let max_bytes = size_mib * 1024 * 1024;

    println!("chase: 16 KiB .. {size_mib} MiB, warmup {warmup}, reps {reps}; counters are per step");
    print!("  {:>9} {:>10}", "size", "ns/step");
    group.names.iter().for_each(|name| print!(" {name:>13}"));
    println!();

    let mut bytes = 16 * 1024;
    while bytes <= max_bytes {
        let n = bytes / slot;
        let next = build_chain(n, SEED);
        // At least 2^20 steps so small chains still run ~1 ms or more, enough to time.
        let steps = n.max(1 << 20);

        let kernel = || chase(black_box(&next), steps);
        let s = measure(warmup, reps, group, kernel)?;

        let size = if bytes < 1024 * 1024 {
            format!("{} KiB", bytes / 1024)
        } else {
            format!("{} MiB", bytes / (1024 * 1024))
        };
        print!(
            "  {:>9} {:>10.3}",
            size,
            s.median.as_secs_f64() * 1e9 / steps as f64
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

fn build_chain(n: usize, seed: u64) -> Vec<u32> {
    let mut v: Vec<u32> = (0..n).map(|i| i as u32).collect();
    let mut s = seed;

    for i in (1..n).rev() {
        let j = xorshift(&mut s) as usize % (i);
        v.swap(i, j);
    }

    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_is_single_cycle() {
        let n = 1000;
        let seed = 2;

        let next = build_chain(n, seed);
        let mut visited = vec![false; n];
        let mut curr = 0;

        for _ in 0..n {
            visited[curr] = true;
            curr = next[curr] as usize;
        }

        assert_eq!(visited.iter().filter(|&&v| !v).count(), 0);
    }
}
