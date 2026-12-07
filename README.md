# cachebench

A small Rust CLI that measures how memory access patterns, branch prediction and
cache-line sharing affect real code, reading hardware counters directly through
`perf_event_open` (no perf crate, no external profiler).

Six experiments, each a few lines of kernel code timed under a counter group:

| experiment | question |
|---|---|
| `seq` | how fast is a plain sequential read? (the baseline) |
| `stride` | what does skipping elements cost once each access needs a new cache line? |
| `pattern` | same accesses, shuffled order: how much do prefetching and overlap buy? |
| `chase` | what is the latency of one load at each level of the cache hierarchy? |
| `branch` | what does an unpredictable `if` cost, and when does the compiler remove it? |
| `share` | what happens when two cores write different variables in the same cache line? |

Step-by-step walkthrough with full tables, analysis and self-check questions: [codelab.md](codelab.md).

## Test bench

| | |
|---|---|
| CPU | Intel Core Ultra 7 258V (Lunar Lake): 4 P-cores (CPU 0-3) + 4 E-cores (CPU 4-7), no SMT |
| L1d | 48 KiB per P-core, 32 KiB per E-core |
| L2 | 2.5 MiB per P-core, 4 MiB shared by the E-cores |
| L3 | 12 MiB |
| Cache line | 64 B |
| OS | Linux 6.14, governor `powersave`, turbo on, transparent huge pages `madvise` |
| Toolchain | rustc 1.97.1, `--release` |

All graphs below are from one run on a P-core (CPU 3), written by the tool to
[`data/`](data/).

## How it measures

- **Pinned.** The process pins itself to one CPU (`--core p|e|<id>`) and opens the
  counter group for that CPU's PMU (P- and E-cores have separate PMUs).
- **Counted.** Each timed pass is wrapped in reset / enable / run / disable / read of
  one group: cycles, instructions, L1d misses, LLC misses, branch misses
  (user space only; needs `kernel.perf_event_paranoid <= 1`).
- **Repeated.** `--warmup` untimed passes, then `--reps` timed passes (odd, default
  21); every number is the median.
- **Cycles over nanoseconds.** The core's clock varies with power state: this run
  sat near 4.6 GHz, earlier runs near 2.3-2.9 GHz. Work inside the core is constant in
  cycles; DRAM latency is constant in ns. Graphs use cycles.
- **Checked.** Results are backed by counters or tests, not inferred from timing:
  branch misses prove a branch exists, `AnonHugePages` proves huge pages were granted,
  and unit tests check the pointer-chase chain is one cycle and the false-sharing
  layouts put the counters on the intended cache lines.

```
cachebench [--core p|e|<id>] [--warmup N] [--reps N] [--pages 4k|2m] [--csv FILE] <experiment>
```

## Results

### Stride: one access per cache line is the cost unit

![ns per access vs stride](images/stride.svg)

Summing every k-th `u32` of a 64 MiB array. Below a 64 B stride, several accesses
share each line fetched from memory, so time per access climbs as the stride grows;
from 64 B on, every access pays for a line of its own (1.6+ L1d misses per access)
and time per access levels off near 5 ns before page effects push it higher.

### Pattern: order alone costs 10x

![seq vs random cycles per access](images/pattern.svg)

The same 16M reads, through an index array in order vs shuffled: 2.0 vs 19.6 cycles
per access. Shuffling defeats the prefetchers, but it is still far below a DRAM
latency because the indices are known ahead, so the core overlaps many misses.

### Chase: the cache hierarchy, one load at a time

![cycles per step vs chain size, 4 KiB vs 2 MiB pages](images/chase.svg)

`i = next[i]` through a random single-cycle chain: each load's address is the
previous load's result, so nothing overlaps and the curve is pure latency. 4 cycles
in L1d, ~10-16 in L2, ~32-57 in L3, ~100 ns in DRAM. With 4 KiB pages the curve
ramps as TLB misses add page walks; 2 MiB pages flatten L2 (23.5 to 16.2 cycles at
2 MiB) and bring L1d misses at 64 MiB from 1.38 to exactly 1.00 per load.

### Branch: each misprediction costs ~24-27 cycles

![cycles per element vs taken percentage](images/branch.svg)

Summing bytes below a threshold over 1 MiB of random bytes. A real branch on random
data peaks at 12.9 cycles per element at 50% taken (0.50 misses per element); sorting
the same bytes makes it nearly free. The plain `if` compiles to `cmov`, which never
mispredicts and costs 0.83 cycles everywhere: faster on random data, slower than a
predictable branch. Subtracting the sorted run (same work, no misses) and dividing by
misses gives 24-27 cycles per misprediction.

### Share: false sharing, 11-29x slower with no shared data

![shared vs padded cycles per increment](images/share.svg)

Two threads on two P-cores each increment their own counter. In one cache line, each
write must pull the line back from the other core: 11.2 cycles per increment in this
run (23.8-29.1 in earlier runs; it depends on how the writes interleave). Padded to
one line each: 1.00 cycle.

### Seq: the baseline

Summing a 64 MiB `u32` array front to back: 0.18 ns (0.82 cycles) per element,
~22 GB/s, with 0.026 L1d misses per element (well under one per 16-element line)
because the prefetchers stay ahead.

## Reproducing

```
cargo build --release
B=target/release/cachebench
$B --csv data/seq.csv seq
$B --csv data/stride.csv stride
$B --csv data/pattern.csv pattern
$B --pages 4k --csv data/chase-4k.csv chase
$B --pages 2m --csv data/chase-2m.csv chase
$B --csv data/branch.csv branch
$B --csv data/share.csv share
```

Each CSV has the experiment's parameters, then `ns` and one column per counter, all
divided by the unit of work (element, access, step or increment), at full precision.
