# GenerateErosion performance

What erosion costs now, what got it there, what is left, and how to re-measure. Before tables,
profiles and failed attempts in full: `claude_docs/research/2026-10-03-doc-trims/PERF-EROSION-evidence.md`.
Section numbers are cited from code and other docs — keep them.

## Where it stands

Ryzen 7800X3D (8C/16T, 96 MB L3), DDR5 at JEDEC 4800 (EXPO off), Windows 11, `--release`,
`--threads 0` (16 threads), 512 iterations, after everything in §18.1:

| | 1000 / 12345 | 4500 / 1337 | 4500 / 4242 |
|---|--:|--:|--:|
| stage, no freeze | 1.05s | 23.3s | — |
| **stage, `--freeze 10`** | **0.45s** | **17.7s** | 1.32x |
| lines frozen | 81.07% | 27.97% | 28.41% |
| traffic | — | 957 → **678 GB** | 672 GB |
| game (Burst, itself parallel) | 3.44s | 65-80s across two traced runs | |

- The walk (`chain`, `generate`) runs with the freeze on — `worldgen/src/stages/erosion/stage.rs`
  passes `Some(DEFAULT_FREEZE)` (10 m). `erosion` and `cost` take it opt-in via `--freeze D`.
- Streaming ceiling measures **50.6 GB/s** on a quiet box. The sweep runs at ~90% of it; the stage is
  on its compulsory traffic floor (§14), so seconds here are bytes.
- Fleet: `cost` at 4500, K=2, ~146 → ~189 candidates/hour with `-Freeze 10` (1.29x, §18).
- Run-to-run spread at 4500 is ~±8% quiet and ±30% while another session builds. Compare arms
  interleaved in one session, never figures across sections.

Superseded and not to be quoted: the old "6.7x slower than Burst" framing (compared a 1-thread port
with a parallel Burst run — docs/history/PORT-STATUS.md §C), the 5.6s/3.1s lead, 1.37 TB / 1.27 TB of
traffic, the 44.3 GB/s ceiling, and the 1.38x prediction for flux tiling.

## How to re-measure

```
task profile   -- --size 1000 --input ../traces/<build>-1000-12345/snapshots --threads 0
task bandwidth -- --size 4500 --input ../traces/<build>-4500-1337/snapshots --threads 0
task domains   -- --size 4500 --input ../traces/<build>-4500-1337/snapshots --threads 0
task cost      -- --seed 1337 --size 4500 --threads 0 [--freeze 10]
worldgen-lab erosion ... --activity | --profile-save FILE | --profile-baseline FILE
scripts/perf/throughput.ps1 -Driver cost -Size 4500 -Threads 16 -NoAffinity [-Freeze 10]
```

- **A/B method:** copy both exes to the scratchpad so no rebuild swaps them, alternate the arms, take
  the **minimum** of ≥5 samples each. Contention only makes runs slower; mean and median drift.
- **Bit check:** the 512-iteration six-array fixture, then `height EXACT` at 4500. Under `--freeze`
  the six-array fixture **FAILS by design — do not "fix" it**; score `height EXACT` plus the
  `height f32 fnv` line (§18).
- `--bandwidth` is not implied by `--profile` (its probe allocates 192 MB). `of ceil` over 100% means
  the pass is cache-served and has nothing to give.
- ns/elem: ~0.1 is vectorised, 2+ is not. An outlier across a size change is a code-path question
  before it is a cache question (§8).

## What shipped

Every change is bit-exact against the fixture and `height EXACT` at 4500. Numbers are the A/B at the
time; figures are not additive.

| # | change | measured | why it is bit-safe |
|---|---|---|---|
| 1 | AVX2 `calculate_angles` | 9.4s → 0.96s, 1000/1T | lane `i` is the scalar op sequence on element `i`; no horizontal reduction |
| 3 | AVX2 `erode_and_deposit` | 4.4s → 0.62s | same |
| 4 | AVX2 `output_flux` | 5.1s → 1.15s | same; `csum4` sums planes lane-wise in Burst's pairwise order |
| 5 | AVX2 `adjust_water_by_flux` | 1.9s → 0.68s | same |
| 6 | AoS→SoA transposes instead of `vgatherdps` in #5 | 1.2s → 0.68s | moves data, no arithmetic |
| 2 | persistent thread pool (§6) | 16T 3.1s → 1.5s, 1000 | changes who runs a chunk, never how; every pass is per-index independent |
| 7 | AVX2 `transport_sediment` + row-incremental `x`/`z` (§7) | 1T 1.7s → 492ms | `cvttps` matches Burst's `cvttss2si`; `--domains` shows the argument never leaves `[0, res-1]` |
| 9 | drop the second `normalize3` in `angles` | not priced | algebraic identity: `squared` is already `dot3(n, n)` |
| 10 | per-row AVX2 gate in `angles` (§8) | 26.6s → 3.2s, 4500 | `fidx` is the identity per index below 2^24; gate is now `res * (z + 2) <= 2^24` |
| 11 | `copy back` as two `mem::swap`s (§8) | 3.7s → 19us | both buffers are overwritten end to end before being read |
| 12 | `fill_ocean` over `par::scatter` (§8) | 4.3s → 2.0s | ocean list holds distinct indices, so writes are disjoint |
| 13 | `calc_min_height` over `map1` (§8) | 1.3s → 0.23s | per-index independent |
| — | `angle` as one scratch row per worker (§10) | 1.137x, peak 995 → 931 MB | a per-iteration temporary read only at its own index |
| — | `flux` tiled into `adjust water` (§12, second) | 32.8s → 29.8s (1.10x) | every flux cell computed exactly once — twice would double the accumulation |
| 17 | `_mm256_stream_ps` for `height_dst`, `sediment` (§12B) | 25.6s → 24.5s (1.045x) | `aligned_run` only moves the scalar/vector boundary; one fence per worker per pass |
| 18 | `angles`+`erode` fused into the sweep (§12C) | 23.5s → 20.3s (1.158x) | one-row lead: `flux(z+1)` reads water rows `z..z+2` before row `z` is written |
| 24 | deep-ocean freeze, `--freeze 10` (§18) | 23.3s → 17.7s, 1.05s → 0.45s | height is frozen under the ocean by construction; only water/flux/velocity differ, never returned |
| 25 | water passes narrowed to the halo (§18.1A) | 736 → 678 GB, **no time** | chunking only |
| 26 | worker bands weighted by live cells (§18.1B) | 1.05x at 4500 | chunking only |
| 27 | `calculate_angles` narrowed to the live run (§18.1C) | required by #26 | chunking only |
| 21 | the iterations on CUDA, `--features gpu-cuda` + `MAPX_EROSION=gpu` (§19) | stage 14.5s → 1.93s, map 30.6s → 18.2s, 4500 | every op an explicitly rounded intrinsic; per-iteration six-array diff EXACT at 1000 and 4500 |

## What is left

| # | change | worth | status |
|---|---|---|---|
| 16 | EXPO in BIOS — kit is DDR5-6400 running at 4800 (§12A) | ceiling ~1.25x | **open, not code**; still off at the 2026-09-11 check |
| 20 | absorb `evaporate`/`fill_ocean`/`rain` into the sweep (§14) | ≤ ~1.05x, less after #25 | open, not worth building |
| 8 | `-C target-cpu=x86-64-v3` | 1.06x | not applied; global codegen change, needs the corpus re-scored |
| — | `transport` at 72% of ceiling | ~0.8s in theory | no mechanism (data-dependent gather, 96-row hops) |
| — | hardware FTZ/DAZ via MXCSR | unknown | needs a per-site ablation first (rejected list, 6) |

Dead, measured: pass fusion of cheap passes (#14, §9), temporal blocking (#19, §13), quiet-band
blocking (#22, §16), region skipping (#23, §17), multi-run freeze masks (§18.1D).

Not determined: whether Burst is 8- or 4-wide. Settle by disassembling `lib_burst_generated.dll` for
`vsqrtps`/`vmulps ymm` in the `GenerateErosionJobs` symbols (method: docs/spec/NATIVE-READING.md).

## Sections

### 1. SIMD — the whole of the original gap

Burst vectorises these kernels; the port was scalar. Hand-transcribed 8-lane AVX2, lane-parallel
only, took size 1000 at 1 thread 22.9s → 5.6s. `angles` gained most (9.8x): a latency-bound chain of
`sqrt`/`div` and `acos_sleef` the compiler will not vectorise. Per-pass table in the evidence file.

### 2. `Trig` dispatch

Hoisted to once per row/block by the vector path. Never priced alone.

### 3. Codegen flags — dead end

`target-cpu=x86-64-v3/v4` bought 1.06x/1.03x and changed no bits: Rust never contracts to FMA, so
the `--quirks fma-*` switches spell fusion with `mul_add`.

### 4. Addressing and gathers

Integer division per cell was not the hot-kernel cost (`rain` ran 0.06 ns/cell with it). For AoS
flux, transposes beat `_mm256_i32gather_ps` (2.8x vs 1.5x): Zen 4 issues a gather as eight loads.

### 5. Cache at size 1000

46 MB fits 96 MB L3. The two passes that did not scale (`fill ocean`, `copy back`) were fixable (§8).

### 6. Persistent thread pool

`par` spawned threads per pass per iteration, ~0.5 ms each on Windows; `rain` went 32ms → 299ms
from 1 to 16 threads. Now `worldgen/src/runtime/par.rs`: one `OnceLock` pool parked on a condvar, one
broadcast per pass; `--threads 1` starts no threads; workers are detached. Safety rests on per-index
independence — a pass that reads an index it does not own breaks it.

### 7. `transport_sediment`

Row-incremental `x`/`z` (here the division was a real share) plus `_mm256_i32gather_ps` over the
clamped index (data-dependent addresses, no transpose alternative). `(int)` in Burst is `cvttss2si`
(out of range → `INT_MIN`), so the vector cast is the faithful one; `mathx::float2int` gives the
scalar path the same semantics, clamping in `i32`. `--domains` confirms the argument stays in
`[0, res-1]` at 1000 and 4500.

### 8. Size 4500 was never memory-bound

66.9s → ~38s, no new kernel. 80% was the AVX2 gate in `angles`, which tested `res * res < 2^24`
per map; 4097² is over by 8 193, so 4500 ran scalar. Now per row; `angles` 0.37 ns/elem at 4500 vs
0.38 at 1000. Plus #11-#13. **The tell:** `angles` at 2.89 ns/elem against 0.38 was read as data
size rather than a code path. One pass degrading far worse than its neighbours across a size change
means check it still runs the same instructions.

### 9. Pass fusion — built, measured, reverted

`fill_ocean`+`rain` and `transport`+`evaporate` fuse exactly, and lost (median 38.5s → 43.8s).
`rain`/`evaporate` are 0.13 ns/elem autovectorised loops; inside a loop with a branch or a gather
they lose vectorisation. **Fusion pays when the absorbed work is scalar anyway; check its ns/elem
first — under ~0.2 it has nothing to give.**

### 10. Thread scaling and the tiling ceiling

The ±30% noise on this box defeated plain and interleaved sweeps; minimum over interleaved samples
of a pinned exe worked. **Four threads saturate the memory system:** 4T vs 16T bought 1.05x / 1.00x /
0.99x on `flux` / `adjust water` / `erode`. Those passes were stall, not compute. The angle-as-scratch
fusion came from here (64 MB → one row per worker). `flux` and `velocity` are **not** temporaries —
both accumulate across all 512 iterations — so they stay full-size.

### 11. The traffic instrument

`--profile --bandwidth` declares bytes per pass and divides by a STREAM triad on the same pool in the
same run. Its first tables (1.37 TB, 44.3 GB/s) are superseded by §14 and §18.

### 12. Four ways to move less

A, B, C below; D is dead (§13). Per-iteration resident set at 4500 is 972 MB; the walk moved
2.75x that because several arrays are touched by more than one pass.

**A. EXPO.** The DIMMs are `F5-6400J3239G16G` at JEDEC 4800: 76.8 GB/s peak vs 96.0 at 6000 (1:1
FCLK, the usual AM5 choice). A BIOS setting and the owner's call; `--bandwidth` re-measures in one run.

**B. Non-temporal stores — done, 1.045x.** `height_dst` in `erode_and_deposit` and `sediment` in
`transport` are written at every index and not read in the pass, so streaming skips the
read-for-ownership. `flux`/`velocity` are read-modify-write and are not candidates. `height_res`
4097 is an odd stride, so `simd::aligned_run` finds each row's aligned start and the scalar kernel
takes a ≤7-cell head as well as the tail.

**C. `angles`+`erode` into the sweep — done, 1.158x**, double the model: unfused, they re-streamed
`height` and `water` just evicted by `flux`+`adjust`. `erode_and_deposit` takes `velocity_part` (the
row), so "never reads another band's velocity" is a signature. Cost: the profiler shows the four
fused passes as one row.

**D. Temporal blocking — dead.** Sized on a radius-1 assumption read from the source; §13 measured 98.

Not worth trying: skipping quiescent cells (rain/evaporate touch every cell), narrower types (the bits
are the product), SoA flux (x-neighbours already share lines under AoS), more threads (§10).

### 12. Tiling flux into adjust water — built, 1.10x

`flux_and_adjust_pass` (now `flux_to_erode_sweep`, extended by §12C) reads flux back out of L2 within
a band. 138 GB removed against 137 predicted; 32.8s → 29.8s. No kernel change: flux stays global and
indexed absolutely. A pre-pass computes each band's first and last row; the fused loop runs the strict
interior one row ahead. **Amplification comes from deleting an array, not from relocating a read** —
the angle fusion beat its traffic model 2.7x because 64 MB left L3; flux banding did not shrink the
footprint and landed on the raw model. Price a fusion at its raw traffic unless it shrinks the
working set.

### 13. Temporal blocking is dead

`transport` gathers from `float2int(z - DT * v[1])`, so its reach is set by the data. `--domains`
at 4500/1337: `dz` −96.2 .. 94.2. Dependency cone 98 rows per iteration; break-even at T=2 is 96.4,
and at a realistic L3 share no tile size works. Not one freak cell: a 16-row halo is violated by
~32 600 cells every iteration. **A radius that is an expression over state must be measured before
anything is costed against it.** `dx`/`dz` and the hop histogram are permanent in `--domains`.

### 14. Compulsory floor

After B and C: sweep 653 GB at 90% of ceiling, `transport` 138 GB at 72% — exactly the 19 + 4
map-units each must touch, so 791 of 957 GB was irreducible. `rain`/`evaporate` (253%/148% of
ceiling) are cache-served, so absorbing them (#20) saves bytes on paper only: ~1.05x at best, plus
three more orderings in the bit-safety argument. The freeze (§18) later moved the floor by
simulating fewer cells, not by touching fewer arrays.

### 15. The only order of magnitude left is a different bus

The RTX 4070 Ti SUPER here has ~672 GB/s vs 50.6, and 16 GB against a 972 MB working set: the
compulsory traffic is ~1.2s vs ~18s. Every float op is already explicit in `mathx`/`simdx`: CUDA
`__fadd_rn`/`__fmul_rn`/`__fdiv_rn` with `-fmad=false`, Burst's contracted sites already recorded
(`Quirks::fma_flux`, `fma_water`), SLEEF polynomials port as written. `float2int` differs
(`__float2int_rz` saturates) but §13's `--domains` shows the argument never leaves range. Acceptance
test: the fixture, then `height EXACT` at 4500. Built and passed: §19.

### 16. Quiet-band screen — not worth building

Blocking only bands that stay quiet: at B=200, T=8 a band passes while its worst hop is under 4.5
rows. Measured 31% pass, worth ≤1.37x on the sim loop — before the halo, a check that cannot be made
in advance, and §13's full machinery. Trading T down is the one knob if reopened.

### 17. Region skipping — dead

`--activity`: 45% of cells but only 9.52% of worker bands bit-identical, the same bands every
iteration. And `water`/`flux`/`velocity` are never inert. Superseded in spirit by §18: the inert cells
were the deep ocean, and the stage never returns the arrays that kept it "live".

### 18. The deep ocean was never simulated

The stage returns only the height field and functions of it. Under the ocean
`CalcMinHeightMapJob` makes `min_height == height`, and `erode` ends `fmax(before - change,
min_height)` with `change >= 0`, so a submerged cell never changes — in the game too.
`active_columns` gives one interval of live columns per row from cells whose five-cell neighbourhood
is at least `--freeze D` metres under; narrowing a row is chunking, not one kernel changed. `water`,
`velocity`, `flux` differ in the frozen region (~1e-5 scale); nobody reads them.

**Where it stands.** On in the walk: the stage driver passes `DEFAULT_FREEZE` = 10 m, after height
f32 was bit-identical with and without it on 41 of 41 (size, seed) pairs, 1000-4500
(`stage.rs`). Opt-in on `erosion` and `cost`. 10 m over 2 m: same time, more distance from the shore.
`--bandwidth` scales the narrowed passes by the live-line share. Throughput: `cost` 1.29x per
candidate; `chain` ~1.08x of wall (erosion is ~32% of a map, and the freeze frees no memory, so K
does not rise).

### 18.1 Increments on the freeze

- **A.** `fill_ocean`/`rain`/`evaporate` narrowed to `grow(active)`: 58 GB, **no time** — their bytes
  were L3 hits. Do not price cache-served bytes as a win.
- **B.** `Par::weighted_bands` cuts on a prefix sum of live cells: imbalance 1.20x → 1.00x, but only
  1.05x — an idle worker on a bandwidth-bound pass wastes no bandwidth. Imbalance is an upper bound.
- **C.** `calculate_angles` takes `cols`. Without it B made size 1000 **regress** 0.5s → 0.8s (the
  ocean worker computed full-width `acos`). **When a split changes what a worker's share costs, every
  pass inside the barrier must respect it, including the ones that looked free.**
- **D.** Multi-run masks: one interval per row already captures 93-100% of deep cells. Closed.

### 19. GPU erosion — built, opt-in

**Enable:** build with `--features gpu-cuda` (cudarc + NVRTC, loaded at runtime from `CUDA_PATH`'s
`bin` on `PATH`), then `MAPX_EROSION=gpu` for `generate`/`chain`, or `worldgen-lab erosion|cost
--erosion gpu`. Unset, or the feature off, is the CPU path unchanged (`task golden` identical). It
falls back to the CPU with a stderr warning when no device or NVRTC loads, or the run asks for
`--trig` other than burst, non-default `--quirks`, `--domains`, `--activity` or `--dump-iters`.

**Shape:** `gpu/erosion.cu`, one thread per cell, four kernels an iteration (`water_turn`, `output_flux`,
`sweep` = adjust + angles + erode, `transport`), ping-pong by swapping device buffers as `copy_back`
does. `prepare_height`, `calc_min_height`, the freeze masks and `float2short` stay on the CPU; the
freeze becomes per-row early-outs. Every float op is `__fadd_rn`/`__fmul_rn`/`__fdiv_rn`/
`__fsqrt_rn` under `--fmad=false --prec-div=true --prec-sqrt=true --ftz=false`; SLEEF `acos`/`sin` are
transcribed op for op; min/max are Unity's compare-select; the one `ftz` site is explicit; constants
are `#define`d as the bit patterns of the Rust values (`gpu/source.rs`).

**Bits:** `worldgen-lab erosion --erosion diff` runs both loops on one input and names the first
diverging iteration per array. Six arrays EXACT over 512 iterations on `1000-12345-erosion` (with and
without `--freeze 10`) and on `4500-1337` with `--freeze 10` — the only run where `fidx` rounds (4097²
> 2^24). GPU alone matches the game's own `iterations.txt` on `1000-12345-erosion` and
`3000-31337-erosion`, and `height EXACT` on both world traces. Controls that must fail do:
`--quirks fma-water` (water diverges at iteration 0) and `--quirks no-ftz` (flux at 70). `task golden`
with `MAPX_EROSION=gpu` on the feature build: identical — every mapcheck row's `.map` and the chain table.
Re-verified on 27148878 after 2d3bd2d (int angle index): `--iter-truth` EXACT on both erosion traces,
`--erosion diff` six arrays EXACT at 1000 (`fma-water` control diverges), mapcheck 10/10 BIT-EXACT;
4500/1337 min of 3: stage 14.5s → 2.02s, `generate` wall 29.8s → 16.8s (1.77x).

**Time,** 2026-10-27, RTX 4070 Ti SUPER, `--release`, 4500/1337, min of 5. Other agents shared the
box, so treat these as upper bounds; the device times varied by <0.1%.

| | CPU | GPU |
|---|--:|--:|
| device time, 512 iterations, `--freeze 10` | — | 1.34s |
| device time, no freeze | — | 1.84s |
| `GenerateErosion` stage in `generate --profile` | 14.5s | 1.93s |
| whole map, `generate` wall | 30.6s | 18.2s |

The stage's 1.93s is ~1.34s of kernels, ~0.35s of context + NVRTC compile + PCIe, and ~0.2s of
`calc_min_height` on the CPU. The whole-map 1.68x is close to the ~1.8x the 2026-10-26 GPU note
estimated. It has not been measured with several maps running at once.

## Rejected: fast, but they change output bits

1. **Fast-math / FMA contraction.** `--quirks fma-water` proves Burst rounds the product first.
2. **`_mm256_rsqrt_ps`.** 12-bit approximation; `math.rsqrt` is `1 / sqrt(x)` to the last bit, and a
   Newton step does not land on the same bits.
3. **`_mm256_max_ps`/`_mm256_min_ps`.** Return the second operand on NaN; `math.max`/`min` return the
   first, and flux needs `min(1, 0/0) == 1`. Use `mathx::fmin`'s 3-instruction form.
4. **Horizontal reductions for `csum4`/`inflow`.** `--quirks csum-pairs` records Burst's pairwise
   association; summing across lanes would change it.
5. **`/ 10.0` as `* 0.1`** in `smoothstep`. 0.1 is not representable.
6. **Hardware FTZ/DAZ via MXCSR.** Would flush at every site, including ones never ablated against
   per-iteration truth. A real candidate once that ablation is run.
7. **Clamping `transport`'s index in float.** Sends overflow to `res - 1` where Burst's
   `cvttss2si` + `math.clamp` sends it to `0`. Clamp in `i32` (§7).

## Tooling

- `worldgen/src/math/simdx.rs` — `mathx` eight lanes wide, including the AoS↔SoA transposes; its
  header states the bit-safety contract and names the three look-alike instructions that are not.
- `runtime/profile.rs` — ns/elem, `--profile-save`, `--profile-baseline`; `runtime/profile/bandwidth.rs`
  — `--bandwidth`.
- `runtime/domain.rs` — `--domains`: observed range of any float a C# `(int)` cast consumes.
