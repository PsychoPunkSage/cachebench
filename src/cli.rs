pub use clap::{Parser, Subcommand, ValueEnum};
use std::str::FromStr;

/// Which CPU to pin the benchmark thread to.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreSel {
    /// A performance core.
    P,
    /// An efficiency core.
    E,
    /// An explicit CPU number.
    Id(u32),
}

impl FromStr for CoreSel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "p" => Ok(Self::P),
            "e" => Ok(Self::E),
            _ => s
                .parse::<u32>()
                .map(Self::Id)
                .map_err(|_| format!("Invalid core: {s}. Use p, e, or a CPU ID")),
        }
    }
}

/// Microbenchmarks for CPU cache and branch-prediction effects.
#[derive(Parser)]
pub struct Cli {
    /// Core to pin to: `p`, `e`, or a CPU number.
    #[arg(long, global = true, default_value = "p")]
    pub core: CoreSel,
    /// Untimed runs before measuring.
    #[arg(long, global = true, default_value_t = 5)]
    pub warmup: usize,
    /// Timed runs; must be odd so the median is a real sample.
    #[arg(long, global = true, default_value_t = 21, value_parser = parse_odd)]
    pub reps: usize,
    /// Page size backing experiment buffers.
    #[arg(long, value_enum, default_value = "4k")]
    pub pages: Pages,
    /// Also write the result rows, at full precision, as CSV to this file.
    #[arg(long, global = true)]
    pub csv: Option<std::path::PathBuf>,
    #[command(subcommand)]
    pub cmd: Cmd,
}

/// Parses a `usize` and rejects even values.
fn parse_odd(s: &str) -> Result<usize, String> {
    let n = s.parse::<usize>().map_err(|e| e.to_string())?;

    if n % 2 == 0 {
        return Err("Value must be odd".into());
    }

    Ok(n)
}

/// Page size for experiment buffers.
#[derive(ValueEnum, Clone, Copy, Debug)]
pub enum Pages {
    /// 4 KiB pages, the default.
    #[value(name = "4k")]
    Small,
    /// 2 MiB transparent huge pages.
    #[value(name = "2m")]
    Huge,
}

/// Experiment to run.
#[derive(Subcommand)]
pub enum Cmd {
    /// Sequential read of a large array (baseline bandwidth).
    Seq {
        /// Array size in MiB.
        #[arg(long, default_value_t = 64)]
        size_mib: usize,
    },
    /// Sum every k-th element of an array, k = 1 .. 1024.
    Stride {
        /// Array size in MiB.
        #[arg(long, default_value_t = 64)]
        size_mib: usize,
    },
    /// Sum an array through an index array, in order vs shuffled.
    Pattern {
        /// Array size in MiB.
        #[arg(long, default_value_t = 64)]
        size_mib: usize,
    },
    /// Pointer chase through a random single-cycle chain: latency per cache level.
    Chase {
        /// Array size in MiB.
        #[arg(long, default_value_t = 64)]
        size_mib: usize,
    },
    /// Sum bytes below a threshold: branch prediction vs how often the branch is taken
    Branch {
        /// Array size in MiB; small enough to stay in cache, so only branches cost time.
        #[arg(long, default_value_t = 1)]
        size_mib: usize,
    },
    /// Two threads increment their own counters: same cache line vs padded apart
    Share {
        /// Increments per thread.
        #[arg(long, default_value_t = 100_000_000)]
        iters: u64,
    },
}
