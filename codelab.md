summary: Measure CPU caches, prefetching, TLBs, branch prediction and false sharing in Rust, reading hardware counters through raw perf_event_open.
id: cachebench
categories: performance
tags: rust,performance,cpu-cache
status: Published
authors: Abhinav Prakash

# Measuring the CPU with cachebench

## Overview
Duration: 5

cachebench is a small Rust CLI that answers six questions about the CPU by running a
few lines of kernel code under hardware counters:

| experiment | question |
|---|---|
| `seq` | how fast is a plain sequential read? (the baseline) |
| `stride` | what does skipping elements cost once each access needs a new cache line? |
| `pattern` | same accesses, shuffled order: how much do prefetching and overlap buy? |
| `chase` | what is the latency of one load at each cache level, and what do TLBs add? |
| `branch` | what does an unpredictable `if` cost, and when does the compiler remove it? |
| `share` | what happens when two cores write different variables in one cache line? |

Each step explains how the experiment is built and why, shows the measured result,
explains it, and ends with questions to check yourself.

### Test bench

| | |
|---|---|
| CPU | Intel Core Ultra 7 258V (Lunar Lake), 4 P-cores (CPU 0-3) + 4 E-cores (CPU 4-7), no SMT |
| L1d | 48 KiB per P-core, 32 KiB per E-core |
| L2 | 2.5 MiB per P-core, 4 MiB shared by the E-cores |
| L3 | 12 MiB |
| Cache line | 64 B |
| OS | Linux 6.14, governor `powersave`, turbo on, transparent huge pages `madvise` |
| Toolchain | rustc 1.97.1, `--release` |

<aside class="negative">
The core clock varies with power state: some runs sat near 2.3-2.9 GHz, others near 4.6 GHz. Work inside the core is constant in <strong>cycles</strong>; DRAM latency is constant in <strong>nanoseconds</strong>. Compare cycles within one table, not across tables from different runs.
</aside>

## Measuring honestly
Duration: 10

Every experiment goes through the same harness, so its numbers can be trusted.

### Pin, then count

The process pins itself to one CPU (`--core p|e|<id>`, via `sched_setaffinity`) and
opens one perf counter group on that CPU's PMU. P-cores and E-cores have separate PMUs
(`cpu_core`, `cpu_atom` under `/sys/devices`), so the PMU type id is looked up for the
pinned CPU and placed in the upper 32 bits of each event's `config`.

| name | perf event | notes |
|---|---|---|
| cycles | `PERF_COUNT_HW_CPU_CYCLES` | |
| instructions | `PERF_COUNT_HW_INSTRUCTIONS` | |
| l1d-misses | `HW_CACHE` L1D / read / miss | not available on the E-core PMU, skipped there |
| llc-misses | `PERF_COUNT_HW_CACHE_MISSES` | requests that miss L3, including prefetches, so it can exceed 1 per access |
| branch-misses | `PERF_COUNT_HW_BRANCH_MISSES` | |

Counting needs `kernel.perf_event_paranoid <= 1`; only user-space events are counted.
The generic `HW_CACHE` LL read-miss event reads 0 on the P-core PMU even when
`perf stat` reports hundreds of millions of L3 misses, so `llc-misses` uses the generic
hardware cache-miss event instead.

### Warm up, repeat, take the median

```rust
(0..warmup).for_each(|_| { black_box(f()); });
for each rep {
    group.reset()?; group.enable()?;
    let now = Instant::now();
    black_box(f());
    let elapsed = now.elapsed();   // stop the clock before the ioctl
    group.disable()?;
    record(elapsed, group.read_counters()?);
}
// report the median time and the median of each counter
```

- **Warmup** runs fault in pages, fill caches and let the clock ramp up.
- **Odd `--reps`** (default 21), so the median is a real sample, not an average of two.
- **`black_box`** hides inputs and results from the optimizer, so it can neither
  precompute the work nor delete it.
- **Per-unit counters**: every table divides counters by the unit of work (element,
  access, step, increment), so rows are comparable.

```
cargo build --release
target/release/cachebench [--core p|e|<id>] [--warmup N] [--reps N] [--pages 4k|2m] [--csv FILE] <experiment>
```

### Check yourself

#### Q. Why stop the clock before `group.disable()`, not after?

<aside class="positive">
<code>disable</code> is an <code>ioctl</code> syscall. Timing it would add a fixed syscall cost to every measurement, which matters most for short kernels.
</aside>

#### Q. Why must `--reps` be odd?

<aside class="positive">
With an odd count the median is one real measured run. With an even count it would be the mean of the two middle runs, a value that never happened.
</aside>

#### Q. What goes wrong without `black_box`?

<aside class="positive">
The compiler sees a loop whose result is unused (or whose input is a constant) and deletes or precomputes it. You would time nothing and get impossibly fast numbers.
</aside>

## seq: the baseline
Duration: 5

Sum a 64 MiB array of `u32` front to back.

```rust
d.iter().map(|x| *x as u64).sum::<u64>()
```

```
cachebench seq
cachebench --core e seq
```

| | P-core (CPU 3) | E-core (CPU 7) |
|---|---|---|
| median | 3.52 ms, 19.1 GB/s | 4.64 ms, 14.5 GB/s |
| cycles / elem | 0.58 | 0.54 |
| instructions / elem | 2.25 | 2.25 |
| l1d-misses / elem | 0.034 | n/a |
| llc-misses / elem | 0.016 | 0.17 |
| IPC | 3.88 | 4.18 |

### Why

- The loop is SSE2-vectorised (`paddq`, 4 elements per iteration), hence 2.25
  instructions per element. 64 MiB is far larger than L3, so it runs at DRAM bandwidth.
- L1d misses are ~0.034 per element, below the 1/16 expected from 64 B lines holding
  16 `u32`s: the hardware prefetchers bring most lines in before the loads reach them.
- Same binary, same instruction count on both cores. The E-core uses fewer cycles but is
  slower because it runs at a lower clock (~1.9 GHz vs ~2.8 GHz). The loop is
  memory-bound: DRAM waits are fixed in ns, so a faster clock spends more cycles waiting.

### Check yourself

#### Q. The E-core needs fewer cycles per element yet takes longer. How?

<aside class="positive">
Memory latency is fixed in nanoseconds. A slower clock means each nanosecond of waiting costs fewer cycles, so the cycle count drops while wall time grows.
</aside>

#### Q. Why are L1d misses below 1/16 per element?

<aside class="positive">
A 64 B line holds 16 <code>u32</code>s, so a plain miss per line would be 1/16. The prefetchers fetch lines ahead of the loads, so many lines are already in L1d on arrival.
</aside>

## stride: the cache line is the unit
Duration: 5

Sum every k-th element of the same 64 MiB array, k = 1 .. 1024. Counters are per
access; accesses = ceil(n / k).

```rust
d.iter().step_by(k).map(|e| *e as u64).sum::<u64>()
```

![ns per access vs stride](images/stride.svg)

| k | bytes | P ns/access | P l1d-misses | P llc-misses | E ns/access |
|---|---|---|---|---|---|
| 1 | 4 | 0.56 | 0.003 | 0.06 | 0.57 |
| 4 | 16 | 0.76 | 0.043 | 0.05 | 1.10 |
| 8 | 32 | 1.42 | 0.30 | 0.20 | 2.16 |
| 16 | 64 | 2.77 | 0.92 | 0.46 | 3.84 |
| 64 | 256 | 6.74 | 0.98 | 1.38 | 7.37 |
| 1024 | 4096 | 9.00 | 1.00 | 2.41 | 12.8 |

### Why

- From k = 16 (64 B, one line) every access lands on a new line, so L1d misses per
  access reach ~1 and each access pays for a whole line.
- Below k = 16 several accesses share one line, so the line's cost is split.
- `step_by(k)` with a runtime `k` compiles to a scalar loop of 8 instructions per
  access, so even k = 1 is ~2.7x slower than `seq`'s vectorised loop over the same memory.

### Check yourself

#### Q. Why does the cost per access jump around a 64 B stride?

<aside class="positive">
Memory moves in 64 B lines. Below 64 B, several accesses share each fetched line; from 64 B on, every access needs a line of its own.
</aside>

#### Q. Why is k = 1 slower than `seq` when both read every element?

<aside class="positive">
Different code: <code>seq</code> vectorises (4 elements per instruction), while <code>step_by</code> with a runtime step stays scalar, so it spends more instructions per element.
</aside>

## pattern: order alone costs 10x
Duration: 5

Sum `data[idx[i]]`, with `idx` either `0..n` or shuffled (Fisher-Yates + xorshift).
Both orders run the same code and make exactly n accesses.

```rust
idx.iter().map(|e| d[*e as usize] as u64).sum::<u64>()
```

![seq vs random cycles per access](images/pattern.svg)

| order | P ns/access | P l1d-misses | P llc-misses | E ns/access | E llc-misses |
|---|---|---|---|---|---|
| seq | 0.56 | 0.034 | 0.07 | 0.77 | 0.27 |
| random | 5.47 | 1.39 | 1.25 | 11.4 | 2.93 |

### Why

- Shuffled order defeats the prefetchers, so almost every access misses all caches.
- It still costs ~5 ns, not a full DRAM latency (~100 ns): every `idx[i]` is read from
  a sequential array and known in advance, so the out-of-order core issues many
  independent loads at once (memory-level parallelism). This measures **throughput**.
- L1d misses exceed 1 per access: ~1 for `data`, ~1/16 for the `idx` stream, and the
  rest from page-table walks, since random access over 64 MiB misses the TLB almost
  every time and the walker reads page-table entries through L1d.

### Check yourself

#### Q. How can random access cost 5 ns when one DRAM access takes ~100 ns?

<aside class="positive">
The CPU doesn't predict anything: it already knows the addresses, because <code>idx</code> is read in order. It starts many loads together, so ~20 misses overlap.
</aside>

#### Q. What would remove that overlap?

<aside class="positive">
Making each address depend on the previous load's result, which is exactly the pointer chase in the next step.
</aside>

## chase: latency, level by level
Duration: 15

Walk `i = next[i]`. Each load's address is the previous load's result, so only one
miss is ever in flight: ns per step is the true **latency** of one access.

```rust
fn chase(next: &[u32], steps: usize) -> u32 {
    let mut curr = 0;
    for _ in 0..steps {
        curr = next[curr as usize];
    }
    curr // returned, so the loop can't be deleted
}
```

### One cycle through every slot: Sattolo's algorithm

A plain shuffle can split `next` into several small loops, e.g. `0 -> 1 -> 0`. A walk
from 0 would stay trapped in a loop that fits in L1d and report fake-fast numbers.
Sattolo's algorithm always yields one cycle through every slot:

```rust
fn fill_chain(v: &mut [u32], seed: u64) {
    for (i, x) in v.iter_mut().enumerate() { *x = i as u32; }
    let mut s = seed;
    for i in (1..v.len()).rev() {
        let j = xorshift(&mut s) as usize % i; // [0, i): never i itself
        v.swap(i, j);
    }
}
```

Starting from n self-loops, every swap glues two loops into one; n - 1 swaps leave one.
A unit test walks the chain n steps from 0 and asserts every slot was visited exactly
once, and fails if `% i` is changed to `% (i + 1)`.

### Huge pages, verified

`--pages 2m` allocates the chain 2 MiB aligned and calls `madvise(MADV_HUGEPAGE)`
**before the first write**, because the kernel picks a page's size when it is first
touched. `madvise` is only a hint, so each row also reports `AnonHugePages` from
`/proc/self/smaps_rollup`, read while the buffer is live: 0 at 4k, the buffer size at 2m.

```
cachebench --pages 4k chase
cachebench --pages 2m chase
```

![cycles per step vs chain size, 4 KiB vs 2 MiB pages](images/chase.svg)

P-core, counters per step (each size runs at least 2^20 steps):

| size | 4k cycles | 4k l1d-misses | 4k llc-misses | 2m cycles | 2m l1d-misses | 2m llc-misses | 2m hugeKiB |
|---|---|---|---|---|---|---|---|
| 16 KiB | 4.0 | 0.00 | 0.00 | 4.0 | 0.00 | 0.00 | 2048 |
| 64 KiB | 5.3 | 0.00 | 0.00 | 5.3 | 0.00 | 0.00 | 2048 |
| 256 KiB | 10.7 | 0.32 | 0.00 | 10.3 | 0.28 | 0.00 | 2048 |
| 1 MiB | 18.9 | 0.82 | 0.00 | 15.4 | 0.82 | 0.00 | 2048 |
| 2 MiB | 24.4 | 0.91 | 0.00 | 16.2 | 0.91 | 0.00 | 2048 |
| 4 MiB | 38.1 | 0.96 | 0.00 | 31.6 | 0.96 | 0.00 | 4096 |
| 8 MiB | 56.1 | 1.00 | 0.05 | 44.2 | 0.98 | 0.01 | 8192 |
| 16 MiB | 117.6 | 1.02 | 0.77 | 90.8 | 0.99 | 0.68 | 16384 |
| 32 MiB | 217.5 | 1.12 | 1.68 | 187.7 | 0.99 | 1.60 | 32768 |
| 64 MiB | 274.1 | 1.38 | 2.09 | 252.9 | 1.00 | 2.04 | 65536 |

`instructions` is 6.0 and `branch-misses` 0.0 per step on every row, so the cost is all
memory.

### Why

- The staircase follows the hierarchy: ~4 cycles in L1d (48 KiB), ~10-16 in L2
  (2.5 MiB), ~30-45 in L3 (12 MiB), then DRAM at ~100-120 ns. `l1d-misses` climbs to 1
  as the chain leaves L1d; `llc-misses` rises once it leaves L3.
- With 4 KiB pages the curve ramps instead of stepping: the TLB covers only a few MiB,
  so larger chains add page walks. 2 MiB pages cut 34% at 2 MiB and ~20% at 8-16 MiB.
- At 64 MiB the saving is only 8%: a page walk costs a few tens of cycles because the
  page-table entries mostly hit in cache. Large next to an L2 hit, small next to DRAM.
- With 2 MiB pages `l1d-misses` is exactly 1.00 at 64 MiB, down from 1.38: the extra
  0.38 per step at 4k were page-table reads, gone once 32 TLB entries cover the chain.
- `llc-misses` stays ~2 per step even with huge pages, so the second L3 miss is not the
  page walk. Likely the adjacent-line prefetcher fetching the other half of each
  128-byte pair, which this event also counts; not verified with a demand-only event.

### Check yourself

#### Q. Why `% i` and not `% (i + 1)` in Sattolo's loop?

<aside class="positive">
With <code>j == i</code> allowed, a swap can do nothing and leave a slot pointing to itself, a loop that never joins the rest. <code>% i</code> makes every swap glue two loops together.
</aside>

#### Q. Why must the seed be nonzero?

<aside class="positive">
xorshift with state 0 returns 0 forever, so every <code>j = 0</code>. The chain is still one cycle, but in order (0 -&gt; 1 -&gt; 2 ...), which the prefetcher follows: a sequential scan, not a latency test.
</aside>

#### Q. Why at least 2^20 steps per size?

<aside class="positive">
At 16 KiB one lap is 4096 steps, ~4 µs: too short to time reliably. Extra laps over a small chain are still the same loop.
</aside>

#### Q. Why call `madvise` before the first write?

<aside class="positive">
The kernel decides a page's size when the page is first touched. Writing first creates 4 KiB pages, and a later <code>madvise</code> is too late.
</aside>

#### Q. Huge pages saved 34% at 2 MiB but only 8% at 64 MiB. Why?

<aside class="positive">
A TLB miss costs about the same few tens of cycles everywhere. Next to a 16-cycle L2 hit that is huge; next to a 250-cycle DRAM access it is noise.
</aside>

#### Q. `pattern`'s random order at 64 MiB costs ~5 ns; `chase` at 64 MiB costs ~120 ns. Why?

<aside class="positive">
<code>pattern</code> knows its addresses up front, so misses overlap (throughput). In <code>chase</code> each address comes out of the previous load, so misses run one at a time (latency).
</aside>

## branch: the cost of a wrong guess
Duration: 10

Sum the bytes below a threshold `t` over 1 MiB of uniform random bytes, so `x < t` is
true for `t/256` of them. The same bytes run in random order and sorted. 1 MiB stays in
L2 and is read sequentially, so cache misses are ~0 and only the branch costs time.

### The compiler removes the branch

The plain version compiles to `cmp` + `cmovae` (pick `x` or 0, always add), so no
branch depends on the data. Forcing a real branch needs something in the taken arm the
compiler may not execute speculatively:

```rust
fn sum_below_cmov(data: &[u8], t: u8) -> u64 {
    let mut sum = 0u64;
    for &x in data { if x < t { sum += x as u64; } }
    sum
}

fn sum_below_branchy(data: &[u8], t: u8) -> u64 {
    let mut sum = 0u64;
    for &x in data { if x < t { sum += black_box(x) as u64; } }
    sum
}
```

`black_box(t)` at the call site keeps the compiler from specializing the loop per
threshold constant.

```
cachebench branch
```

![cycles per element vs taken percentage](images/branch.svg)

P-core, counters per element:

| taken% | random cmov cycles | random branchy cycles | random branchy br-miss | sorted branchy cycles | sorted branchy br-miss |
|---|---|---|---|---|---|
| 0.0 | 0.83 | 0.67 | 0.000 | 0.67 | 0.000 |
| 12.5 | 0.84 | 5.29 | 0.164 | 0.72 | 0.000 |
| 25.0 | 0.84 | 8.66 | 0.290 | 0.76 | 0.000 |
| 37.5 | 0.85 | 11.79 | 0.409 | 0.80 | 0.000 |
| 50.0 | 0.84 | 13.43 | 0.497 | 0.85 | 0.000 |
| 62.5 | 0.84 | 10.41 | 0.405 | 0.89 | 0.000 |
| 75.0 | 0.83 | 7.84 | 0.287 | 0.93 | 0.000 |
| 87.5 | 0.82 | 5.15 | 0.164 | 0.97 | 0.000 |
| 99.6 | 0.84 | 1.15 | 0.004 | 1.01 | 0.000 |

`cmov` is 0.82-0.85 cycles with 0 branch misses on every row in both orders.

### Why

- Random order: each outcome is independent of the last, so the predictor has nothing
  to learn. Misses peak at 0.50 per element at 50% taken and fall off symmetrically; at
  99.6% the 0.004 is the 1/256 of bytes equal to 255.
- Sorted order: the outcome flips once per pass, so misses are ~0 and the same work
  runs up to 16x faster.
- Cost of one miss: subtract the sorted row (same work, no misses), divide by misses:
  (13.43 - 0.85) / 0.497 = 25.3 at 50%, (5.29 - 0.72) / 0.164 = 27.9 at 12.5%.
- At 12.5% the predictor misses 0.164 per element, more than the 0.125 of always
  guessing the common outcome: it keeps fitting patterns to random history.
- `cmov` costs the same everywhere because it always does the work: it wins on random
  data and loses slightly to a predictable branch (0.84 vs 0.67 at 0% taken).
- Sorted `branchy` rises from 0.67 to 1.01 cycles as more elements take the arm: that
  is the taken-path work itself, not misses.

### Check yourself

#### Q. The first version showed a flat line and 0 branch misses. What happened?

<aside class="positive">
The compiler turned the <code>if</code> into a conditional move. With no data-dependent jump there is nothing to mispredict. The branch-miss counter is what proves it.
</aside>

#### Q. How does `black_box(x)` force a real branch?

<aside class="positive">
<code>cmov</code> computes both sides and then picks one. The compiler may not run an opaque operation on a path the code says not to take, so it must keep a jump.
</aside>

#### Q. What does 0.5 branch misses per element mean?

<aside class="positive">
Five wrong guesses for every ten bytes, i.e. half the <code>if</code>s. The loop-back branch is also predicted, but it is always right.
</aside>

#### Q. Why is sorted order so much faster for the same work?

<aside class="positive">
The outcome is "yes, yes, ... yes, no, no, ... no": one change per pass, so the predictor is wrong about once in a million bytes.
</aside>

## share: false sharing
Duration: 15

Two threads increment their own `u64` counters; they never touch each other's.

### The idea, in four steps

1. Memory moves between cores in whole **64-byte lines**, never single variables.
2. Before a core writes, it must hold the **only** copy of the line; every other copy
   is invalidated (cache coherence).
3. If `a` and `b` share a line, a write to `a` invalidates the other core's copy, which
   holds `b`. The line **ping-pongs** between the cores on every write: sharing that is
   "false" because no data is shared.
4. Fix: give each variable its own line.

```rust
#[repr(C, align(64))]
struct Shared { a: AtomicU64, b: AtomicU64 }   // one line

#[repr(C, align(64))]
struct Line(AtomicU64);
#[repr(C)]
struct Padded { a: Line, b: Line }             // one line each
```

A unit test checks the layouts by comparing `address / 64` (the line number) of the
two counters, not the raw addresses, which always differ.

### The run

The main thread (timed and counted) increments `a`; a partner thread pinned to another
core of the same type keeps incrementing `b`.

```rust
fn bump(c: &AtomicU64, iters: u64) {
    for _ in 0..iters {
        c.store(c.load(Relaxed) + 1, Relaxed); // single writer: no lock prefix needed
    }
}

std::thread::scope(|scope| {
    scope.spawn(|| {
        pin(partner).expect("pin partner");      // pins this (partner) thread
        ready.store(true, Relaxed);
        while !stop.load(Relaxed) { bump(b, 1000); }
    });
    while !ready.load(Relaxed) { std::hint::spin_loop(); }
    let r = measure(warmup, reps, group, || bump(a, iters));
    stop.store(true, Relaxed);
    r
})
```

```
cachebench share
```

![shared vs padded cycles per increment](images/share.svg)

P-cores, main CPU 3, partner CPU 0, 100M increments, per increment:

| layout | ns | cycles | l1d-misses |
|---|---|---|---|
| shared | 6.38 | 29.14 | 0.011 |
| padded | 0.22 | 1.00 | 0.000 |

### Why

- Shared: each write first pulls the line back from the other core, so every increment
  pays a core-to-core transfer: 29x slower with no data shared at all.
- Padded: each core keeps its own line in L1, so an increment is one store, 1 cycle.
- `l1d-misses` stays near 0 even when shared: each load reads the value this thread just
  stored, which store-to-load forwarding supplies without reading L1. The cost is in the
  store waiting for ownership, which this read-miss event does not count.
- Shared is noisy (11 to 29 cycles across runs): the cost depends on how the two cores'
  writes interleave.
- 64-byte padding was enough here. Some libraries pad to 128 bytes on x86 because the
  adjacent-line prefetcher fetches lines in 128-byte pairs; the struct is only 64-byte
  aligned, so this run does not show whether the two lines shared a pair.

### Check yourself

#### Q. Why is padding to 64 bytes enough, rather than 4096?

<aside class="positive">
Coherence works on 64-byte lines. Once the counters are in different lines, a write to one never invalidates the other; more padding only wastes memory.
</aside>

#### Q. Why `load` + `store` instead of `fetch_add`?

<aside class="positive">
<code>fetch_add</code> is <code>lock xadd</code>, ~20 cycles even uncontended. Each counter has one writer, so a plain load and store is correct, and the slowdown measured is the line moving, not the atomic instruction.
</aside>

#### Q. Why wait for the `ready` flag before timing?

<aside class="positive">
Spawning and pinning a thread takes time. Without the flag, the first timed runs could happen with no partner writing, giving fake-fast numbers.
</aside>

#### Q. Why `thread::scope` instead of `spawn` + `join`?

<aside class="positive">
The partner borrows locals (<code>b</code>, <code>stop</code>, <code>ready</code>). With <code>spawn</code>, an early <code>?</code> return or a panic could skip the <code>join</code> and leave the thread writing freed memory, so the compiler forbids the borrow. <code>scope</code> joins every thread on every path, so it allows it.
</aside>

#### Q. Why pin the partner to a different core of the same type?

<aside class="positive">
On the same core the threads take turns and never fight over the line. On a core of the other type, its different design and clock add noise.
</aside>

## Recap
Duration: 3

| lesson | number to remember (this machine) |
|---|---|
| the cache line (64 B) is the unit of memory traffic | stride cost rises until 64 B |
| known addresses overlap, dependent ones don't | random `pattern` ~5 ns vs `chase` ~100+ ns in DRAM |
| one load's latency per level | L1d 4, L2 ~10-16, L3 ~30-55 cycles, DRAM ~100 ns |
| TLB misses matter most when data is fast | 2 MiB pages: -34% in L2, -8% in DRAM |
| a mispredicted branch | ~25-28 cycles |
| compilers may remove branches | plain `if` became `cmov`, 0 misses |
| false sharing | 11-29x slower, fixed by one line per writer |

The overview, latest data and reproduction steps are in the
[README](https://github.com/PsychoPunkSage/cachebench#readme).
