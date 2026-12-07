mod bench;
mod branch;
mod chase;
mod cli;
mod cpu;
mod csv;
mod mem;
mod pattern;
mod perf;
mod seq;
mod share;
mod stride;

use clap::Parser;

use cli::{Cli, Cmd};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let cpu = cpu::resolve(&cli.core)?;
    cpu::pin(cpu)?;
    let pmu = cpu::pmu_type(cpu)?;
    let group = perf::Group::new(pmu, perf::EVENTS)?;
    // SAFETY: `sched_getcpu` takes no arguments and has no preconditions.
    eprintln!(
        "pinned to cpu {} (running on {}), pmu type {}",
        cpu,
        unsafe { libc::sched_getcpu() },
        pmu
    );

    let mut out = csv::Csv::create(cli.csv.as_deref())?;
    let (w, r) = (cli.warmup, cli.reps);
    match cli.cmd {
        Cmd::Seq { size_mib } => seq::run(&group, size_mib, w, r, &mut out)?,
        Cmd::Stride { size_mib } => stride::run(&group, size_mib, w, r, &mut out)?,
        Cmd::Pattern { size_mib } => pattern::run(&group, size_mib, w, r, &mut out)?,
        Cmd::Chase { size_mib } => chase::run(&group, size_mib, w, r, cli.pages, &mut out)?,
        Cmd::Branch { size_mib } => branch::run(&group, size_mib, w, r, &mut out)?,
        Cmd::Share { iters } => share::run(&group, iters, cpu, w, r, &mut out)?,
    }
    out.finish()?;

    Ok(())
}
