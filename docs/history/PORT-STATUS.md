# Port status — measured 2026-09-01

> **History.** Current target and status: [TARGET-BUILD](../status/TARGET-BUILD.md); last verified results: README § Status.

> **§A and §B are superseded by [COVERAGE.md](../status/COVERAGE.md) (2026-09-02).** The "6 of 91 verified"
> and the SKIP tally below predate the whole-pipeline captures. Read docs/status/COVERAGE.md for what is proven;
> §C onward (perf, parallelism, worker) still stands.
>
> **[CONSOLIDATION.md](CONSOLIDATION.md) (2026-09-03) is newer than both** for stage coverage. The
> `main` lane merged in, adding three registered classes this document has never counted —
> `GenerateDungeonBase` (54/54 segments, bit-exact), `GenerateDungeonGrid` (20/20 prefabs,
> bit-exact) and `ProcessProceduralObjects` (alpha half, blocked on a fixture) — and unioning the
> two lanes' `PlaceMonuments` accept chains, and takes `cliff_chain::MIN_ROTATION = 0` — order 109
> is bit-exact with it and both chain placements land on the `j = 0` rung that `10` never tries.
>
> **Trap #1 above caught me while I was writing that document.** A step that flipped the constant
> back never rebuilt, so it scored a binary from different source and I wrote up a source-vs-
> measurement contradiction that does not exist. When an IL reading and a stage score disagree,
> suspect the score: IL has no build cache.
>
> **§C's perf numbers predate the erosion flux fusion**, which landed with the merge. Re-measure
> before quoting them.

Every number here came from a run today on this machine (16 cores), not from the docs. Commands:
`task test:all`, `task verify:all`, `task cost`, `task profile`. Build 286 server present at
`C:/steamcmd/steamapps/common/rust_dedicated`.

Headline: **70 checks pass, 3 fail, 36 skip** across the six fixtures (exit 3 — the task is
fail-fast). 37 of the 91 stage rows are scored by a real diff and PASS, 34 of them at every size
scored; two further PASSes are vacuous (see §A). Four of the 37 are the base generators, which FFI
into `RustNative.dll` rather than reimplementing it. The port is currently *slower* than the game it
is replacing — see §C, which is the finding that matters most for the worker goal.

## A. Ground truth

`task test:all` — **58 passed, 0 failed** in 10.0s, including
`stages::erosion::tests::matches_the_size_1000_fixture_every_iteration` (the 512-iteration fixture).

`task verify:all` — **70 PASS, 3 FAIL, 36 SKIP** across the six fixtures. Exit code 3. The task is
fail-fast, so `4500-1337-all2`'s failures stop it before the last two fixtures; those two were run
separately for the table below.

| trace | PASS | FAIL | SKIP |
|---|--:|---|--:|
| `286-12345-1000` | 1 | — | 7 |
| `1000-12345-all2` | 31 | — | 6 |
| `4500-1337` | 4 | — | 4 |
| `4500-1337-all2` | 29 | GenerateRiverLayout, GenerateRailLayout@51, GenerateRoadLayout@71 | 5 |
| `4500-1337-ue` | 4 | — | 7 |
| `gjk-witness` | 1 | — | 7 |

Every SKIP is one of the eight hand-written checks; the discovered per-boundary rows never skip —
an unported class is dropped from the table (`verify.ps1:231`).

The three FAILs are the known open items — see §E.5 (rail spur point 0, a capture gap), §E.6
(`Road 59` point 8, 6.1e-5) — plus `GenerateRiverLayout` at 4500 on the newer capture: every river
start and per-river walk is EXACT, but the port keeps 5 paths where the game kept 4 (node counts
346/321/188/139 vs ours 327/321/278/229). The older `4500-1337` capture still PASSes the same
check, so this is a build drift, not a regression in the port. Not yet diagnosed.

**Two PASSes are vacuous** and must not be counted as verification. `GeneratePowerlineTopology`
(@91/@92) decompiles to an empty `Process` body — the powerline topology bits are written by
`GeneratePowerlineLayout` two orders earlier — and `GenerateTextures` (@351/@7220) leaves every
layer byte-identical too; an identity port passes both layer diffs. `GenerateTextures` does have
real evidence, but from the traces' `layers/*.bin` blobs, not from its layer diff.
`layers/terrain.bin` is a seventh World layer, added by `GenerateTerrainMesh` via
`World.AddMap("terrain", …)`, not by `GenerateTextures`.

One fixture defect remains:

- **`286-12345-1000/gjk-out.bin` is stale** — 120000 answers against the 140000 pairs
  `designed_pairs()` now poses, so verify skips it (correctly, and says so). Only `gjk-witness`,
  which carries `gjk-in.sha256`, still scores GJK.

Snapshot coverage is the real ceiling on what any of this can prove:

```
286-12345-1000/snapshots   021-GenerateErosion{,-in}
1000-12345-all2/snapshots  all 91 boundaries {,-in}, incl. 003-GenerateHeight
4500-1337/snapshots        015-PlaceMonuments{,-in}  023-GenerateRiverLayout{,-in}
4500-1337-all2/snapshots   all 91 boundaries {,-in}, incl. 003-GenerateHeight
4500-1337-ue/snapshots     013/015/017/019-PlaceMonuments{,-in}
gjk-witness                (no snapshots — designed pairs, belongs to no seed)
```

Most `-in` dirs in the `-all2` traces are a `same-as.txt` pointer at the previous stage's output
rather than a byte copy; the loader follows it (`verify.rs:271`). An absent `-in` payload is not
absent coverage.

**Scorer audit** (BIT-EXACT-METHOD §3 says pre-2026-07-31 scorers used `==` and were blind to
`-0.0` vs `+0.0` and to NaN). Checked today: every scorer now compares `to_bits()` —
`verify.rs:219`, `monuments.rs:62`, `monumentreplay.rs:145`, `cli/acos.rs:89`,
`cli/monuments/report.rs:20,86`. The one bare `==` left, `oracle/boxes.rs:313`, compares
*zero-ness* on both sides deliberately. The §3 defect is fixed; today's PASSes are trustworthy.

## B. Stage table

91 stages. Classification by what the code implements and what a fixture actually proves.

**This table is superseded by the by-class count immediately below it — read both or neither.** Its
"66.4% not started" counts stage *instances* against a classification that predates the placers and
`GenerateRailLayout`, and it reads as though most of the remaining speed is in unwritten code. It is
not: 90.2% of the traced run is covered by a ported class and no remaining class is over 1.9%.

| status | stages | share of the 4500 run | share of the 1000 run |
|---|--:|--:|--:|
| verified bit-exact | 6 | 26.7% (73.4s) | 17.6% (3.5s) |
| ported, unverified | 18 | 6.9% (18.9s) | 20.5% (4.0s) |
| not started | 67 | 66.4% (182.1s) | 61.9% (12.2s) |

**Superseded — re-measured 2026-09-01, after the placers and `GenerateRailLayout`.** Counting by
class against `4500-1337-all2/stages.jsonl` (7223 stage instances, 295.1 s traced):

| | ms | share |
|---|--:|--:|
| covered by a ported class | 266.2 s | **90.2%** |
| not started | 28.9 s | 9.8% |

*Covered by a ported class* is weaker than *verified*: it means an implementation exists and at
least one instance of that class has been scored, not that this instance has. The long tail is now
what is left — no remaining class is over 1.9% of the run:

```
5.6s  1.9%   2  GenerateDungeonBase        3.1s  1.1%     2  CollateTrainTracks
3.7s  1.3%   2  GenerateRailMeshes         2.9s  1.0%     2  GenerateDungeonGrid
3.3s  1.1%   4  ProcessProceduralObjects   2.8s  0.9%     2  PlaceMonumentsRoadside
                                           2.6s  0.9%  6907  AddToHeightMap
```

**Verified (6).** `GenerateErosion` (#10, 65.2s @4500), `GenerateRiverLayout` (#11, 7.4s), and
`PlaceMonuments` at orders 13/15/17/19 — which are **Canyons, Jungle Swamps, Lakes, Oasis**,
i.e. the four `unique_environment/*` instances, together 0.8s of the 4500 run. Supporting
functions verified alongside: `GetHeight`, `GetNormal`, the river walk, `OBB.SqrDistance`.

**Ported but unverified (18).** The four base generators (`GenerateHeight`/`Biome`/`Topology`/
`Splat`) now score EXACT as `base layers` against both `-all2` traces — but they FFI into
`RustNative.dll` (see §D.1), so a PASS proves the call path, not a reimplementation. Plus the other
14 `PlaceMonuments` instances: the
class is ported and its shared machinery is exercised by the four verified orders, but no
instance under `monument/*` has ever been scored. That includes **Main Monuments (order 43,
8.9s)**, the expensive one, whose `ResourceFolder` spans four size classes and whose prefab set
is nothing like a canyon's.

**Not started (67).** Top of the cost list at 4500:

```
52.2s  19.0%  PlaceCliffsUniform    Cliffs Hills Small
39.9s  14.5%  PlaceCliffsUniform    Cliffs Hills
15.9s   5.8%  PlaceDecorUniform     Coastal Rocks
 9.9s   3.6%  GenerateRailLayout    Rail Layout
 8.8s   3.2%  GenerateRailTerrain   Rail Terrain
 8.2s   3.0%  PlaceCliffs           Coastal Cliffs
 6.3s   2.3%  GeneratePowerlineLayout
```

`GenerateRailLayout` (order 51) has since been ported too — see §E.5. It shares `pathfinder.rs` and
`pathconnect.rs` with `GenerateRoadLayout`; three PathFinder transcriptions existed before that and
two remain (`stages::rails` keeps a narrower one for Rail Branching and Rail Siding, and
`rail_ring` a third).

`docs/spec/PLACEMENT-SPEC.md` covers `PlaceMonuments` gates only. The cliff and decor placers — 39% of the
4500 run — now have a spec, [PERF-PLACERS.md](../perf/PERF-PLACERS.md), and both uniform placers are ported
and **bit-exact on every stage scored so far**: `PlaceDecorUniform` orders 121/123/125 and
`PlaceCliffsUniform` orders 113/115 at size 1000, matching the game on every funnel row and every
placement. `worldgen decor|cliffs --order N --trace <placers> --input <all-stages>/snapshots` runs
them. `PlaceCliffs` (9.8 s) is the one class of the four still unported.

**They had a captured trace all along, and this doc said they did not.** Scene fields are in
`stages.jsonl`; `prefabs.json` holds 31 181 `Decor` placements in `World.AddPrefab` order; and
`traces/1000-12345-all2` holds a per-stage-boundary snapshot for every cliff and decor order. The
one thing genuinely missing was the decor prefab rules, which `MonumentDump` scopes to `monument/*`
— now captured by `probe/DecorDump.cs` (107 prefabs, 20 folders).

## C. Parallelism — and the speed problem

### The port is now faster than the game — as of 2026-09-01

Size 1000, `GenerateErosion`, same 512 iterations, all on this machine. See
[PERF-EROSION.md](../perf/PERF-EROSION.md) for the investigation.

| | 1 thread | 16 threads |
|---|--:|--:|
| C# / Burst in RustDedicated — **itself parallel, see below** | — | **3.44s** |
| port, before this work | 22.9s | 6.0s |
| **port, with AVX2 kernels** | **5.8s** | **2.9s** |
| port, plus the persistent thread pool | 5.8s | 1.6s |
| **port, plus the `transport` rewrite — current tree** | **5.2s** | **1.5s** |

**The 3.44s baseline was never single-threaded**, so the old "6.7× slower" reading compared a
serial port against a parallel game. `GenerateErosion` in `Assembly-CSharp.dll` schedules every
pass as an `IJobParallelFor` batched across Unity's worker threads —
`GetBatchSize(int length) => length / JobsUtility.JobWorkerCount` at line 65, used by every
`Schedule`/`ScheduleByRef` from line 109 to 228, with one `dependsOn.Complete()` at 239.

The real gap was SIMD: Burst vectorises these kernels and the port was scalar. Four kernels
hand-transcribed to 8-lane AVX2 (lane-parallel only, no horizontal reductions, no FMA) took
1 thread from 22.9s to 5.8s. `task verify:all` was unchanged by the rewrite (10 PASS / 0 FAIL /
25 SKIP against the four fixtures of the day; §A has current totals) with
`GenerateErosion  iters EXACT (512 iterations, all six arrays); height EXACT` — the rewrite moved
no bits. AVX2 is runtime-detected (`simdx.rs:38`, gated at `erosion.rs:28`) with a scalar
fallback, which matters for a worker VM that does not expose it.

So the premise now holds for the one stage measured against the game: **2.3× faster than
RustDedicated at 16 threads** at size 1000, and at parity at 4500 (64.3 s against 65.2/79.8 s
traced), where the stage turns memory-bound. That is one stage of 91, and it says nothing yet about
end-to-end.

### Size 4500, measured end to end per stage — 2026-09-01

Every ported stage run against its own captured boundary, `stage --order N --trace 4500-1337-all2`,
which now prints load and run apart. `traced` is that stage's own `ms` in the same capture.

| order | stage | our run | traced | |
|--:|---|--:|--:|--:|
| 21 | GenerateErosion | **38.2s** | 73.7s | 1.9x |
| 57 | GenerateRailTerrain | 2.66s | 9.25s | 3.5x |
| 146 | GenerateErosionSplat | 1.87s | 1.98s | 1.1x |
| 90 | GeneratePowerlineLayout | 1.62s | 6.28s | 3.9x |
| 108 | GenerateCliffTopology (x2) | 0.15s each | 0.28s | 1.9x |
| 79 | GenerateRoadTerrain | 0.83s | 4.52s | 5.4x |
| 53 | GenerateRailBranching | 0.46s | 2.17s | 4.7x |
| 47 | GenerateRailRing | 0.45s | 2.80s | 6.2x |
| 51 | GenerateRailLayout | 0.45s | 17.79s | 39.9x |
| 71 | GenerateRoadLayout (Trail) | 0.34s | 7.67s | 22.3x |
| 69 | GenerateRoadLayout | 0.24s | 1.63s | 6.8x |
| | the other 12 ported stages | 0.63s total | 1.44s | |

Snapshot load is 0.05-0.12 s per stage and is excluded — in a real run the maps are already in
memory.

**The placers, measured at 4500 for the first time (2026-09-01):**

| order | class | port | game | |
|--:|---|--:|--:|--:|
| 114 | PlaceCliffsUniform | 8.29s | 34.04s | 4.1x |
| 116 | PlaceCliffsUniform | 5.76s | 27.55s | 4.8x |
| 126 | PlaceDecorUniform | 2.96s | 16.93s | 5.7x |
| 124 | PlaceDecorUniform | 0.05s | — | — |
| 110, 112 | PlaceCliffs | **blocked** | 20.12s | needs scene volumes |
| x18 | PlaceMonuments | not measurable here | 30.04s | trace has no draw streams |

So the **end-to-end picture at 4500** is roughly: erosion 38 s, the placers ~22-26 s (18.4 s
measured plus PlaceMonuments at the observed 3.5-5.7x), everything else ~10 s — call it **~73 s**,
with `PlaceCliffs` unportable and excluded. Erosion is **~52%** of it and still the single biggest
item by a wide margin; the placers together are second. See docs/perf/PERF-PLACERS.md for the exactness
results, which are the more important half of that run.

**Both stages that were slower than the game are now ahead of it** — fixed 2026-09-01, both still
bit-exact. `stage --profile` (new: `StageCtx` now carries a `par` and a `profile::Shared`) is what
made the split visible, and in both cases the guess about where the time went was wrong.

- **`GenerateCliffTopology` 0.87 s → 0.15 s, from 3.1x slower to 1.9x faster.** The per-cell sweep
  is per-index — it reads and writes only its own topology entry — so it chunks under the same
  argument the erosion passes use. Parallelising it is ~7x of the win. The `acos` removal is the
  other 12%: `angle` is non-increasing in its cosine, so `angle(n) > 30` is `cosine < c*` for a
  threshold **bisected for using `angle` itself** (`unity::angle_threshold`), never derived in
  closed form. Six tests pin it, including every representable cosine within 4096 ulps of the
  boundary. Measured over six runs each: 107.9 ms median against 123.0 ms — two runs of two samples
  had called it a wash, which it is not.
- **`GenerateErosionSplat` 2.53 s → 1.87 s, now 1.1x the game.** The `acos` guess was wrong here:
  the angle sweep is 4% of the stage and parallelising it saves 0.5 s, while 96% is the splat
  accumulate loop. That loop **cannot** be chunked — it reads the splat map bilinearly while
  writing it, so a row split would read a neighbour row another thread had already modified. What
  did help is memoising the 8 m topology disc query on the three column indices it actually depends
  on (1.9 s → 1.6 s), plus putting the cheapest predicate first: the C# tests the slope last, but
  all three gates are pure reads so the order is free.

### Where erosion's time actually goes

`task profile`, 16 threads, 512 iterations, both sizes, both `height EXACT`:

```
                 1000                4500              ns/elem
fill ocean      288ms  19.4%    4.0s   6.2%      0.61 → 1.11
flux            274ms  18.4%    7.7s  12.1%      0.51 → 0.90
angles          204ms  13.7%   24.8s  38.7%      0.38 → 2.89
adjust water    173ms  11.6%    7.6s  11.8%      0.32 → 0.88
erode           146ms   9.8%    8.3s  12.9%      0.27 → 0.96
copy back       129ms   8.7%    3.6s   5.5%      0.24 → 0.41
transport       118ms   7.9%    4.2s   6.5%      0.22 → 0.49
```

No pass is scalar any more at size 1000. **The 4500 column above is superseded and its conclusion
was wrong** — "identical code" was the false premise. `calculate_angles` gated its AVX2 kernel on
`res * res < 2^24`, and at 4500 the map is 4097² = 16 785 409, over the bound by 8 193, so *two
rows of 4097* disqualified all of them and the pass ran scalar. `angles` was not degrading 7.6×
from cache; it was a different code path. The gate is now per row (`res * (z + 2) <= 2^24`, the
largest index a row touches), and the pass runs at **0.37 ns/elem at 4500 against 0.38 at 1000** —
size-independent, which is what settles it. Three smaller fixes followed: `copy back` is two buffer
swaps (3.7 s → 19 µs), `fill_ocean` chunks its index list through the new `par::scatter`
(4.3 s → 2.0 s), and `calc_min_height` was serial for no reason (1.3 s → 0.23 s).

**66.9 s → ~38 s at 4500 (median of six runs, spread ±3 s), every variant `height EXACT`** and
`iters EXACT (512 iterations, all six arrays)` at 1000. Erosion is now ~2× faster than the game
rather than at parity. The three passes that remain — `erode`, `flux`, `adjust water`, 65% of the
stage — sit at 0.9-1.0 ns/elem against a streaming floor of 0.13, so *they* are the genuine
memory-bound case. See docs/perf/PERF-EROSION.md §8, including why the ns/elem column showed this all along
and was misread.

Fusing passes to walk the maps fewer times is the obvious next move there and it **does not work** —
built, measured, reverted (docs/perf/PERF-EROSION.md §9). `rain` and `evaporate` are already autovectorised at
0.13 ns/elem, and folding them into a neighbour carrying a gather or a data-dependent branch costs
more vectorisation than it saves traffic.

**Tiling is the move that is left, and its ceiling is now measured: 12-16 s of the 38 s** — which
against the ~73 s end-to-end total above is **16-22% of a whole map**, not the 29% a
ported-stages-only denominator suggested. Going
from 4 threads to 16 buys 5% on `flux`, **0% on `adjust water` and nothing on `erode`** — four
threads already saturate the memory system, so the compute under those 24 s is nearly free and only
less traffic can collect it. Getting that number needed a method change, not a quiet machine:
pin the binary and take the *minimum* over interleaved samples, since contention only ever inflates.
See docs/perf/PERF-EROSION.md §10 for the design of the first increment and what it costs.

### Cross-stage parallelism: no

`stageSeed(i) = worldSeed + i` with no shared RNG (PORT-SPEC §3) means the *seeds* are
independent, which is not the same as the stages being independent. Stages consume the maps
earlier stages wrote — erosion rewrites the height map that every later placer samples, and
`landmarks.rs` documents that the monument list "accumulates across every earlier monument stage,
so it is an *input* to a stage rather than something it can rebuild: two stages with identical
seeds and maps score differently if the monument list differs." The 91-stage order is a data
dependency chain. Treat cross-stage parallelism as unavailable until a per-stage read/write set
is captured and proves otherwise for a specific pair — that capture does not exist today.

### Intra-stage, per expensive stage

- **GenerateErosion (24%) — already parallel and already proven.** `par.rs` chunks by index;
  every kernel "writes only its own index and reads only arrays it does not write", so chunking
  changes no arithmetic. `verify.ps1` runs it at `--threads 0` and gets EXACT, so the claim is
  tested, not asserted. 3.8× on 16 cores.
- **PlaceCliffsUniform ×2 + PlaceDecorUniform + PlaceCliffs (39%) — read, and the site loop is
  *sequential*.** Superseded by [PERF-PLACERS.md](../perf/PERF-PLACERS.md). The draw count per site is
  fixed, so the site *positions* are computable in parallel — but `World.AddPrefab` applies the
  placed prefab's `TerrainModifier`s inline, and `TerrainMap<T>` shares one array between its read
  and write buffers, so every later site sees the write. Measured: skipping the modifiers places
  2 804 rocks where the game places 20. A fan-out is speculation with rollback, not independence.
  The dependency is between *placements* (500 in 593 752 sites at order 115), not between sites, so a
  speculate-and-confirm fan-out is exactly equivalent — it was built, verified bit-identical at every
  thread count, and **reverted**: the pivot is not the bottleneck in any of these stages, so it
  parallelised the wrong quarter. See docs/perf/PERF-PLACERS.md's rejected list. Single-threaded, the port is
  already 3.2-6.2x the game per stage.
- **The three layout stages (`GenerateRailLayout`, `GenerateRoadLayout` ×2) — 0.35-0.58 s each,
  against 17.8 s traced for the rail one.** They were 15-20 s until measured, and the cost was in
  neither the A* nor the costmap: `pathconnect::library` walked *every sibling trace's*
  `monuments.json` to resolve the prefab path connectors, parsing **1.57 GB of JSON** — a
  `-MonumentSurvey` dump alone is 996 MB — for data the trace's own 2 MB dump already answered. It
  now stops as soon as every wanted prefab name is covered, which cannot change an answer because
  first-file-wins already means a later file is only ever consulted for a name no earlier one
  carried. **34x on order 51, and it was silently costing `GenerateRoadLayout` 15 s a run too.**

  The A* got a real fix as well, worth ~1.3x on its own. `IntrusiveMinHeap` is a sorted singly
  linked list, so `Add` is a linear scan and a search that queues 140 000 nodes is quadratic —
  which is most of what the stage costs *in the game*. `pathfinder::Frontier` reproduces its pop
  order exactly at `O(log n)`: the list is a min-heap keyed `(order ascending, sequence
  descending)` with the head held outside it, because the insertion scan starts at `head.child` and
  so can never displace the head. Ordering is not arithmetic, and all three stages produce byte-
  identical output across the change. `MAPX_PATHFINDER_STATS=1` reports each search's shape — it is
  what showed the searches were only ~820 k pops and therefore never the problem.
- **A real constraint to keep stating:** float addition is not associative. Any reduction whose
  order changes is a correctness change. Chunking that preserves per-index independence (what
  `par.rs` does) is safe; a parallel sum is not.

### What can honestly be claimed about end-to-end speed

Nothing end-to-end yet — 26.7% of the 4500 run is verified and 66.4% is unwritten. But the two
stages that *have* been measured against the game are now both at or ahead of it: erosion is 64.3 s
at 4500 against 65.2/79.8 s traced, and 1.5 s at 1000 against 3.4 s. A credible speed claim needs
the cliff/decor stages ported and the pipeline runnable end to end. The `cost` harness already
exists to measure it.

**Where the speed is — revised 2026-09-01.** The previous reading, "not in erosion, because Burst
already vectorises it and at 4500 it is memory-bound anyway", was wrong on its second clause and so
on its conclusion: erosion had 23 s sitting in a disabled AVX2 path and is now 37.3 s against the
game's 73.7 s. It is still 74% of the port's ported-stage time at 4500, so it remains the place
where a second is worth most, even at 2× the game.

After that the honest list is: the placers (39% of the game's run, single-threaded managed C# over
20 M mostly-rejected sites, and unmeasured at 4500 — no placer trace exists at that size); the two
stages the port is *slower* at, both for the same per-cell `acos`; and inside erosion, fusing
`angles` into `erode` so the 85 MB angle map is never materialised.

## D. What the lightweight worker still needs

1. **`RustNative.dll`.** The four base generators are *not reimplemented* — `native.rs` FFIs into
   the game's own DLL. That is good news for a worker: the library "imports only KERNEL32 and
   PSAPI, so it runs outside Unity with nothing but the buffers", and it is loaded dynamically,
   so the binary builds without a game install. It was a Windows x86-64 DLL only until `native.rs`
   grew a `dlopen` arm: **the Linux server's `libRustNative.so` exports the same five names and the
   four generators are bit-exact on Linux against both `-all2` traces.** See `docs/deploy/LINUX-WORKER.md` for
   the numbers, the one-file (1.1 MB) native dependency, and what is still untested there.
2. **Prefab metadata.** `worldgen replay` scores against rules captured in the trace
   (`cli/monuments/load.rs` reads the trace's prefab dump; `landmarks.rs` reads `landmarks.json`).
   Verified-as-replay is not the same as able-to-generate. Standalone generation needs prefab
   bounds, priorities and filters read from the asset bundles — the viewer's UnityFS reader is the
   existing route in.
3. **Memory at 4500.** 1000 is 1,050,625 height cells; 4500 scales roughly 20×, and erosion holds
   six arrays. Unmeasured. Measure it before sizing a worker.
4. **No end-to-end run exists.** `cost` runs base layers → erosion → river layout and stops. There
   is no path from `(seed, size)` to a `.map`, so there is nothing to deploy yet.

## E. Next, in order

1. **Re-capture `286-12345-1000/gjk-out.bin` at 140000 pairs**, so `OBB.SqrDistance` scores on more
   than `gjk-witness`. (The paired ask — a `GenerateHeight` snapshot — is done: both `-all2` traces
   carry it and `base layers` PASSes at both sizes.)
2. ~~**Vectorise `acos_sleef`.**~~ Done, along with the persistent pool and `transport`. Erosion is
   at parity with the game at both sizes; see docs/perf/PERF-EROSION.md.
3. ~~**Port the placers.**~~ All four classes done and bit-exact where a snapshot can answer them —
   `PlaceDecorUniform` (121/123/125), `PlaceCliffsUniform` (113/115), `PlaceCliffs` (111) — with
   every map byte-exact too. See docs/perf/PERF-PLACERS.md. Two things remain there: Unity's native
   `eulerAngles` decomposition, which is the one differing height cell at order 125; and
   `PlaceCliffs` order 109, which needs `EnvironmentManager` scene state a snapshot cannot supply.
4. **Verify one `monument/*` PlaceMonuments instance** — Main Monuments (order 43) — to confirm
   the class generalises past `unique_environment`.
5. ~~**`GenerateRailLayout` misses four points.**~~ ~~**`GenerateRoadLayout` (71) misses one.**~~
   **Both closed — and neither was a maths bug.** Confirmed 2026-09-03 by running the *same binary*
   against two traces:

   | trace | order 51 | order 71 |
   |---|---|---|
   | `4500-1337-all2` | 4 nodes, \|d\| 6.8e-5 | `Road 59` point 8, 6.1e-5 |
   | `4500-1337-connect` | **bit-exact** — 6 paths, 1683 nodes | **bit-exact** — 88 paths, 5638 nodes |

   The diagnosis recorded here — "needs the entrance's parent transform chain" — was right about the
   cause and wrong about the fix. Composing the chain was never necessary: `Snapshots.cs` now records
   `$worldPosition`/`$worldForward` off each *placed* connector and `monuments::read` prefers it, so
   the port reads Unity's own answer instead of recomputing it. One field closed both stages. See
   `worldgen/src/stages/rail_layout.rs:17-30`.

   **Older captures still print the residual**, because the information is not in them. A per-stage
   miss is therefore not automatically a port bug — check the trace's vintage before believing it.
   This entry stood for two days and sent a later session chasing a solved problem.
