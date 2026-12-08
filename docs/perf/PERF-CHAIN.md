# Where the walk's time goes

> **Read this as history.** The numbers below are from September 2026, on builds 286 and 287, and
> mostly at size 1000. The current picture — a size-4500 map in about 33 s, with the per-stage
> changes that got it there — is in
> [the 2026-10-03 perf pass](../../claude_docs/research/2026-10-03-perf/README.md) and
> [the 2026-09-30 survey](../../claude_docs/research/archive/2026-09-30-perf/README.md). `generate --profile`
> is now the tool of record, not `chain --profile`; commands written here as `worldgen <cmd>` are in
> `worldgen-lab`.

`cost` times the twelve stages a seed search runs. PERF-EROSION and PERF-PLACERS go deep on one stage
each. This is the whole `chain` walk — the only driver that runs every ported stage in order — and
until 2026-09-04 nothing timed it.

```
task chain:profile -- --trace ../traces/1000-12345-all2 --size 1000
cargo build --release --features memprofile      # adds the churn / allocs columns
```

## What the table says

| column | means |
|---|---|
| `run` | the stage's own `implementation.run`. How fast the port is. |
| `game` | the capture's own `ms` for that order, from `stages.jsonl`. |
| `vs game` | `game / run`. Above 1.00x the port is faster than what it replaces. |
| `score` | reading the snapshots back and diffing. Harness, not port. |
| `churn` | bytes the allocator handed out during the stage — not bytes held. |
| `allocs` | how many calls it took. A stage at millions is allocator-bound. |
| `io` | bytes the scorer read off disk. |

`churn` and `peak` answer different questions and disagree completely: one 64 MB array scores 64 MB
on both; a 4 KB `Vec` per candidate over two million candidates scores ~0 on peak and gigabytes here.
Only the second is a bandwidth problem. `worldgen-lab mem` and `scripts/perf/mem.ps1` still own peak.

## The result of the first run

Size 1000, 92 stages. **Scoring was 1% of the walk** — the harness was never the cost — and 76% of it
was three stages. Every fix below is answer-preserving; the walk's verdict was 36 chained / 47
identity / 2 unscored / 5 patched / 2 failed before and after each one.

| | before | after |
|---|--:|--:|
| port compute | 484.0s | **39.0s** |
| allocator churn | 38.37 GB | 30.01 GB |
| order 71 `GenerateRoadLayout` | 144.4s | 10.8ms |
| order 69 `GenerateRoadLayout` | 121.0s | 11.1ms |
| order 51 `GenerateRailLayout` | 102.7s | 13.9ms |
| order 49 `GenerateDungeonGrid` | 7.0s | 2.3s |
| order 103 `GenerateDungeonBase` | 6.5s | 1.8s |
| monument stages, total | 66s | 6.2s |

Not one of those was an algorithm. All five were dump readers.

## The finding worth keeping

**Every probe dump re-serialises `prefabAttribute` under every nested component, and it is ~99% of
the file.** A `monuments.json` record is 44.6 MB of which `terrainAnchors` is 44.5 MB, because each
of its 905 anchors carries a 49 KB copy of the prefab id map — and the port reads five floats per
anchor. `dungeonrules.json` is 662 MB with the same shape under `terrainModifiers`.

`json::parse_skipping(text, json::DUMP_NOISE)` steps over a named key's value at any depth without
building it. A skipped key reads as *absent*, which is what a dump that never wrote it would give.
`probe/AssetRuleSweep.cs` already drops the same key before writing, so the readers were the ones
behind.

Apply it to any new reader of `monuments.json`, `dungeonrules.json` or a dump of that family, and
measure `rules convert`-style walk time as well as parse time — the walk over the built `Value` cost
more than the parse did (5.1s against 4.8s).

## The method, which mattered more than any single fix

The monument loader took four attempts and the first three landed short:

| | `rules load` |
|---|--:|
| cache the file text | 44.7s → 35.5s |
| cache the object split too | → 16.2s |
| index each record's head | → 13.7s |
| skip `prefabAttribute` | → 2.6s |

Each aimed at what the previous measurement implied. "The loader is slow" was never resolved into
*which part of the loader*, so every fix was a guess dressed as an inference. What settled it was
`monumentrules::cost` — read / index / select / parse, plus bytes and records handed to the parser —
which said `select 0.00s, parse 5.01s, 530 records, 1.00 GB`. The 530 records the index selected
**were** the gigabyte.

Same lesson one level up: `GenerateDungeonGrid` was 7.0s and 32.9M allocations, and timing its eight
phases put **0.5ms** in them. Attacking the lattice search would have been a week spent on 0.5ms.

**Time the load separately before touching the algorithm**, and if a fix lands short, add an
instrument rather than another fix.

## The second pass: 39.0s -> 10.3s

Same driver, same verdict, one week later. Where the first pass found one dead key, this one found
that **every expensive load in the walk was being repeated** — nine stages merging the same
`assetrules.json` set, thirty asking the same trace for the same env-volume scene, thirty-five
resolutions re-parsing the same siblings' `world.json`.

| | first pass | second pass |
|---|--:|--:|
| port compute | 39.0s | **10.3s** |
| allocator churn | 30.01 GB | **3.23 GB** |
| peak live | - | **411.4 MB** |
| vs the game's 26.7s | 0.68x | **2.6x faster** |

| | before | after | what it was |
|---|--:|--:|---|
| `PlaceRoadObjects` x3, `PlacePowerlineObjects` x2 | ~880ms each | 1.4ms | `assetrules::locate` re-merged every sibling per stage |
| `PlaceDecorUniform` x9 | ~500ms each | 6-14ms | `placer::scene` called `Dump::read`, which also pulls the 187 MB `env_volume_checks.json` it never reads |
| `PlaceDecorUniform` 121/123 | 1.2s each | ~55ms | the decor slice re-read and re-parsed per stage |
| `grid: locate run` / `locate oracle` | ~450ms each | ~2ms | `runstate::vintage` and the 662 MB needle scan, both memoised |
| `rules read` | 2.4s | 1.9s | `monuments.json` deflated on the way in |

The load memos are all sound for one reason, stated once: **`traces/` holds committed captures and
nothing in this repo writes to it**, so the second answer to a question about a dump *is* the first.

`json::deflate` is the other half. `parse_skipping` avoids *building* the dead key but still walks
past it, so twenty-one questions of a 1.09 GB file walk 1.09 GB twenty-one times. Deflating rewrites
the key's value to `0` once, on the way in, streaming a record at a time
(`json::deflated_file`) — 1.00 GB handed to the parser became 57.2 MB, and the transient that made
peak 1.17 GB is gone. Streaming costs ~0.3s against reading whole; that is the price of the 760 MB.

**Two rows read as disasters and are neither.** Order 11 `PlaceMonuments` at 0.04x and order 33
`PlaceRiverObjects` at 0.00x are the *first* stage of their family, so each is charged the whole
cold load for every stage after it — the monument file for eighteen, the asset merge for nine. The
profiler bills first touch, which is right, but a row is not a stage's own cost until you have
checked whether it is the one that paid.

## Port against the game

Size 1000, seed 12345, the 90 stages the port ran: **10.35s against 26.62s, 2.57x, ahead on 70 of
90.** But that average hides two regimes, and only one of them is a like-for-like comparison.

**Against actually-native code the port loses.** `GenerateHeight`, `GenerateBiome`,
`GenerateTopology` and `GenerateSplat` are `RustNative.dll` — see the `rust-worldgen-is-native` note.

| order | stage | port | game | vs game |
|---|---|--:|--:|--:|
| 3 | GenerateHeight | 55.3ms | 44.8ms | 0.81x |
| 5 | GenerateBiome | 60.7ms | 9.3ms | 0.15x |
| 7 | GenerateTopology | 63.9ms | 22.2ms | 0.35x |
| 9 | GenerateSplat | 62.9ms | 6.0ms | 0.10x |
| | **subtotal** | **242.8ms** | **82.3ms** | **0.34x** |

**Against the managed C# stages it wins by a lot**: `PlaceMonuments` 2.78x over 18 instances,
`GenerateErosion` 5.27x, `PlaceCliffsUniform` 3.91x, `PlaceDecorUniform` 3.86x, `GenerateDungeonBase`
3.05x, and 70x-800x on the stages size 1000 gives nothing to do.

Three rows drag the total and none is an algorithm — each is the first stage of its family and is
billed the family's whole cold load: order 11 the 1.91s `monuments.json` load for eighteen, order 49
the 1.1s `dungeonrules.json` read, order 33 the ~0.85s `assetrules` merge for nine. Excluding the
four native stages and those three loads, the managed stages are **6.06s against 26.19s — 4.3x**.
That is a decomposition, not a measurement.

**The `game` column is an upper bound.** It is the capture's own per-stage `ms`, recorded with the
probe's Harmony hooks attached and its dumps being written, and that overhead has never been
isolated. Every ratio above is therefore at or below the truth. Isolating it needs a timing-only
capture with the dumps off.

## Size 4500, and why its throughput number is soft

```
task chain:profile -- --trace ../traces/4500-1337-full2 --size 4500
```

**Read the verdict before the times.** At 4500 the walk is `8 chained / 2 identity / 0 unscored /
5 patched / 78 failed`, against `36 / 47 / 2 / 5 / 2` at size 1000. It drifts at order 13
`PlaceMonuments "Canyons"` — 66 height cells of 20.25M, 180 splat — and everything after runs on
state the port got wrong.

**That drift is a capture gap, not a port defect.** The chain says so itself: *"no
placement-matrices.json — monument transforms come from landmarks.json, which is 1-2 ulps out"*.
`traces/1000-12345-all2` carries `placement-matrices.json`; `traces/4500-1337-full2` does not. Same
shape as the `residual-may-be-the-trace` note — re-capture at 4500 with `MAPX_PLACEMENT_MATRIX`
before reading any 4500 score as a port result.

| | port | game | |
|---|--:|--:|--:|
| compute, one map | **73.0s** | 1055.2s | **14.5x** |
| maps/hour, one map at a time | 49.3 | 3.4 | |

Harness scoring is another 17.5s and is not part of generation. Ahead on 85 of 91 ran stages.

Re-measured 2026-09-04 after PERF-EROSION §12B and §12C: the walk was 78.2s at 13.5x, and erosion
inside it went 25.4s -> 21.3s. Erosion is now 29% of the walk and still its largest single row, at
**3.03x** against the game (21.3s vs 64.5s) — a much thinner margin than the 5.27x it holds at size
1000, because at 4500 the port is bandwidth-bound and the game is not yet.

**78.2s is a lower bound on the port's cost, so 13.5x is an upper bound on the win.** A drifted
stage often has nothing to place, and the giveaway is the ratio: `PlaceJungleVines` 9.7ms against
26.9s (2779x), `PlaceMonumentsOffshore` 2.6ms against 38.3s (14770x), order 150 `PlaceMonuments`
at 715x. Those are stages that found no work, not stages that did it fast.

The four `RustNative.dll` generators are the one clean like-for-like row and they **hold their
ratio across the size change**: 6.0s against 1.67s = 0.28x, where size 1000 gave 0.34x. Port time
scaled 24.7x for 20.25x the area, the game's 20.3x. No new cliff — see `size-gates-disable-fast-paths`
for what one would have looked like.

## At 4500 the bottleneck was peak RSS, and it was one line of one stage

Peak live was **8.43 GB** per map against 411.4 MB at size 1000, and on a 16-core / 31 GB box that
was the whole throughput story — three maps fit, thirteen cores idled.

The profile could not say *which* stage held it: `mem::peak` is one number for the whole process, so
a walk ending at 8 GB reads the same whether one stage spiked or ninety each carried a share.
`Chart::peaks` (new) splits every stage into **carried** — live when it began — and **added**, its
own working set. The answer was not a share:

| order | stage | carried | added | peak |
|---|---|--:|--:|--:|
| 90 | GeneratePowerlineLayout | 316.5 MB | **8.12 GB** | 8.43 GB |
| 53 | GenerateRailBranching | 316.3 MB | 1.39 GB | 1.70 GB |
| 21 | GenerateErosion | 192.4 MB | 827.6 MB | 1020.0 MB |

One stage, and the memos the second pass added were innocent — `carried` never exceeds ~360 MB.

**The cause was `prefabAttribute` again.** `powerline_layout::connects` was the one reader of
`monuments.json` the first pass missed: `read_to_string` + `json::parse`, building a `Value` tree
over all 1.09 GB to recover a table of a few hundred connect points. Switching it to
`deflated_file` + `parse_skipping`, which is what every other reader of that dump already did:

| | before | after |
|---|--:|--:|
| order 90 `run` | 11.1s | **1.8s** |
| order 90 vs game | 0.51x | **3.20x** |
| order 90 churn / allocs | 8.14 GB / 41.27M | **253.8 MB / 1.43M** |
| walk peak live | 8.43 GB | **1.70 GB** |
| walk churn | 34.24 GB | 26.35 GB |
| walk port compute | 90.2s | **78.2s** |

Size 1000 is the acceptance test, because order 89 `chained` there and is `STALE` at 4500: verdict
`36 / 47 / 2 / 5 / 2` unchanged, `Powerline EXACT (1 paths, 25 nodes)`, tests 419+5.

Peak RSS stops gating: three maps fit in 31 GB before, eighteen after. **It does not follow that
throughput rises 6x** — see the section below, which measures it and finds ~2x.

**A wrong fix first, kept here because the method is the finding.** 8.12 GB of `added` in a
pathfinding stage reads as an unbounded search arena, and `PathFinder.arena` is in fact never reset
between searches. Compacting the dead frontier out of it was written, tested and measured at
**exactly zero** — the arena reaches 1417 nodes over 21 searches, because `MAX_DEPTH` bounds
expansions and the costmap is 600x600. A probe of `mem::live`/`churn` across the stage's phases put
8.12 GB and 41.22M of the 41.27M allocations inside `connects` in one reading. *Attribute to a call
before fixing it*, even when the structure of the code makes the guess obvious — this is the
`dumps-carry-a-dead-key` lesson, and it cost a build to relearn.

The remaining compute leaders at 4500:

| order | stage | port | game | |
|---|---|--:|--:|---|
| 21 | GenerateErosion | 25.3s | 64.5s | 32% of the walk; 2.55x, no known waste |
| 114/116 | PlaceCliffsUniform x2 | 11.5s | 59.3s | 5.16x |
| 53 | GenerateRailBranching | 2.1s | 1.9s | **0.90x — now the only managed stage the port loses to**, and the new peak holder at 1.39 GB |

## The "largest honest deficit" was the harness, not the port

**Retracted: the four `RustNative.dll` stages were never 3.6x behind the game.** The open list below
carried "6.0s against 1.67s, 8% of the walk, the largest honest single deficit the port has" from the
2026-09-04 pass. Re-profiled 2026-09-11, the gap was two readers, both in `stages/base_layers.rs`,
and neither is a generator:

- **`warm_up` re-ran `generate_height` for every stage that needed the library warm.** The dependency
  is real — `RustNative` builds process state on its first height call and the other three read it —
  but it is a *process* property, so orders 5/7/9 were each paying a full height map to establish
  something order 3 had already established. 1.4s apiece at 4500.
- **`setup` re-parsed the trace's `world.json` per stage**, and that file is 53 MB at 4500, of which
  `spawnTimings` is 53. Four stages, six scalars each, four full `Value` trees.

`warm_height` memoises the first warm-up on everything the call reads; `world` memoises the parse on
the trace directory. The boundary comparison is unchanged and still runs per stage, against the
memoised map — which is the part that was load-bearing.

| | before | after | |
|---|--:|--:|---|
| orders 3/5/7/9, size 4500 | 6.0s | **1.86s** | vs the game's 1.67s: 0.34x -> **1.12x** |
| orders 3/5/7/9, size 1000 | 242.8ms | **108.3ms** | vs 82.3ms: 0.34x -> **0.76x** |
| walk port compute, 4500 | 77.5s | **73.9s** | |

Acceptance: verdicts unchanged at both sizes (`35 / 47 / 2 / 5 / 3` at 1000, `8 / 2 / 0 / 5 / 78` at
4500), all four rows still `chained`, tests 419+5.

**The same pathology, a third time, in `runstate::read_vintage`.** A resolution asks every sibling
capture for its seed/salt/size/build, and that reader parsed each `world.json` whole — 590 MB across
the 30 captures carrying a `prefabs.json`, to recover 120 scalars. `parse_skipping` with
`spawnTimings` took `grid: locate oracle` from **1.7s to 202ms** and the size-1000 walk from 12.8s to
11.7s. `placer::rules::world_seed` had already solved this for its own field by reading the head of
the file; `assetrules::load` had already memoised it; this was the third reader and the one nobody
had costed.

**What generalises.** Three passes have now found the same shape — `prefabAttribute` in the prefab
dumps, the repeated loads in the second pass, `spawnTimings` here — and the tell is always a ratio
that looks like an algorithm being slow. A row at 0.10x vs the game is worth one attribution probe
before it is worth a single line of kernel work, because four times out of five so far it has been a
reader. The corollary for the open list: **a "deficit" is a claim about the port only after the load
beside it has been timed separately.**

## The monument funnel, and the 68% that never read a distance

`monument search` was the largest row on the open list below and was written up as "genuine compute
… no known waste in it". It was 3.3s at size 1000 and 9.9s at 4500 — 13% of the walk. Nobody had
counted what it does, so the first step was a funnel, size 1000, one walk:

```
4 264 176 candidates → too close 2 893 256 (67.9%) → past score 1 370 920 (32.2%)
    → past filters 986 563 (23.1%) → past anchors 308 140 (7.2%) → past check 94 418 (2.2%)
9 509 645 GJK distance calls — 2.2 per candidate
```

Doubling the two `get_distance_info` loops into a sink priced them at **1.2s of the 3.3s (36%)**.

**The gate order is the game's and cannot be touched** — `PlaceMonuments.Process` is one `||` chain
and `ApplyTerrainAnchors` rewrites `pos.y` between two of its terms, so the cheapest-first rewrite
that PERF-PLACERS applied to the decor placers is not available here. What *is* available is the
first line: **67.9% of candidates are rejected by `too_close_at`, and a rejected candidate's
`DistanceInfo` is never read** — `evaluate` returns before `score`, before the `Scored` push,
before everything.

So the thresholds now go *into* `get_distance_info` as `distanceinfo::Reject`, which may prove the
reject from the box **centres** and return `None` without running either GJK walk. Sound because a
box contains its own centre, so `distance(A, B) <= |centre(A) - centre(B)|`, and `sqrt` is monotone:
a centre gap under the threshold puts the true minimum under it. A candidate that survives takes
exactly the path it always did.

| | before | after | |
|---|--:|--:|---|
| `monument search`, size 4500 | 9.9s | **5.7s** | −42% |
| `monument search`, size 1000 | 3.3s | **2.7s** | −18% |
| walk port compute, 4500 | 73.9s | **66.1s** | −10.5% |

4500 gains far more than 1000 because the gain scales with the length of the placed list, and size
1000 averages only 2.2 monuments to measure against.

**~~A measured dead end beside it.~~ Retracted 2026-09-11 — it was priced at the wrong size.** The
other idea — keep the running minimum and skip a GJK call whose bounding-sphere *lower* bound
already exceeds it — was instrumented, counted **39.3% of calls prunable, worth ~0.47s at size
1000**, and shelved.

That number came from the one size where it cannot pay, and the paragraph directly above says so:
the gain scales with the length of the placed list, and size 1000 averages 2.2 monuments. Re-counted
at 4500:

| order | gjk pairs | prunable |
|--:|--:|--:|
| 43 `Main Monuments` | 4 914 800 | **61.3%** |
| 100 `Caves` | 201 481 | **60.1%** |
| 63 `Swamps` | 58 429 | 26.7% |

**Built, and the "cost" was backwards.** The three `max*` fields were described as what the prune
*costs*; they are what made it impossible. A maximum needs every pair evaluated, and nothing reads
them — `monumentscore::score` and `too_close_at` take only the minima, and a grep over `src` finds
no reader outside `distanceinfo.rs` at all. Removing them is what unlocks the skip.

| order | before | after | |
|--:|--:|--:|--:|
| 43 | 5.974s | **4.407s** | −26% |
| 100 | 2.938s | **2.590s** | −12% |
| 63 | 2.593s | **2.221s** | −14% |

`stage --order N --claims`, the driver that actually runs the 8x10000 search — without `--claims` the
selection half does not run at all and the row times only the terrain application, which is what
made the first attempt at these numbers meaningless.

Exact by the same argument as the centre reject: `distance(A,B) >= |cA - cB| - rA - rB` for boxes
inside their bounding spheres, the update is a strict `<`, so a skipped pair could never have been
taken; the 0.99 margin covers GJK's own ~1e-4 relative tolerance. The bound is built from
`Spawn::centre` and the unrotated extents rather than an `Obb`, so the pruned path costs **one**
quaternion rotation against `Obb::new`'s four plus the walk.

**The candidate funnel that found it**, printed per instance now — arrivals, not survivors:

| order | candidates | measured | scored | beat best | filters | anchors | placement | accepted |
|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 43 | 789 019 | 553 709 | 279 304 | 97 373 | 65 717 | 10 277 | 732 | 717 |
| 100 | 93 119 | 39 487 | 38 813 | 38 813 | 38 813 | 113 | 113 | 65 |
| 63 | 57 640 | 49 655 | 13 808 | 6 249 | 6 249 | 566 | 146 | 68 |

It also corrects a comment in `placement.rs` that read "68% of candidates die on the line below":
the centre reject removes **29.8%** at order 43, 57.6% at order 100 and 13.9% at order 63. It is a
per-stage number, and quoting one instance's as the family's is what the funnel exists to stop.

Acceptance is the score stream, which records `min_same_type` and `min_different_type` per
candidate — the exact values the prune touches: **draws 555/555, 16248/16248, 20448/20448,
15867/15867, scores 57/57, byte-identical to the pre-change run.** Tests 419+5.

**Acceptance is the score stream, not the walk.** `verify.ps1 -Trace traces/4500-1337-ue` replays
four `PlaceMonuments` instances against `MAPX_MONUMENT_SCORE`: **draws 555/555, 16248/16248,
20448/20448, 15867/15867 and scores 57/57, all EXACT** — and byte-identical to the same run with the
change stashed out. Walk verdicts unchanged at both sizes, tests 419+5.

## Maps per hour is not wall time over 3600, and a map is not one core

**A retracted number first.** Freeing peak RSS was written up here as 118 -> ~736 maps/hour, from
"1.70 GB each, so 16 fit, times 46 maps/hour each". Both halves are wrong: a map is not
single-threaded, and four of them do not run four times as fast as one. Measured on the 16-core /
31 GB box, size 4500, wall via `Stopwatch` and CPU via `Process.TotalProcessorTime`:

| configuration | wall | CPU | maps/hour |
|---|--:|--:|--:|
| one map, erosion 16 threads (shipped) | 107.5s | 401.1s | 33.5 |
| one map, erosion 4 threads | 96.7s | 404.2s | 37.2 |
| one map, erosion serial | 139.8s | **188.3s** | 25.7 |
| **four maps concurrent, erosion serial** | 203.5s | — | **70.8** |

So the real figure is **~71 maps/hour**, an order of magnitude under the retracted one, and 4x the
maps bought 2.75x the throughput — the box is already contending at four.

**`--threads` is not what caps the pool.** `Pool::run` sets `remaining = self.workers` and calls
`notify_all` regardless of `Par.threads`, so every pass wakes all sixteen workers and only the
chunking varies. That is why 16 threads and 4 threads cost the same 401/404 CPU-seconds; only
`Par::new(1)`, which returns before touching `pool()` at all, moves it.

**Erosion's parallelism is a latency win and a throughput loss.** Serial it is 71.1s of the walk's
122.0s; at sixteen threads it is 25.4s. That is 2.80x of wall for 4.0x of CPU-seconds — 17.5%
efficiency, which is what PERF-EROSION §"Four threads saturate the memory system" already predicts.
On an idle box the spare cores are free and it is the right default. Filling the box with maps
inverts that: the same work then costs 213 CPU-seconds that another map wanted.

**What actually binds is memory traffic.** PERF-EROSION prices the stage at 1.37 TB moved against a
44.3 GB/s STREAM ceiling, with the three big passes at 76-87% of it. Concurrent maps share one bus,
so the ceiling is per box and not per core — which is why four serial maps, using ~5.4 of 16 cores,
still lost 25% to contention. **More cores cannot be spent here; only less traffic can.** The tiling
project in PERF-EROSION §11 is the lever, and it is the only one that moves this number.

Two caveats on the 70.8. The walk reads **10.57 GB per map** scoring snapshots, which real
generation would not, so some of the contention at four is disk and page cache rather than DRAM —
untangling them needs a `--no-score` run that does not exist. And this is the drifting 4500 walk,
so the compute is a lower bound (see above).

## Maps/hour measured properly for the first time — and RAM ran out before the bus did

Three things had to be built before this number could be taken at all, and two of them were silent
bugs that would have invalidated it:

- **`chain --no-score`.** The walk compared every layer to the capture — 10.57 GB of reads and 20.7s
  per map at 4500, work no production run would do. The flag withholds the boundary from `step` and
  **not** from `patch`, so the same world is built. Harness time 20.7s -> 0.5s, disk 10.57 GB -> 0.
- **`chain` ignored `--threads`.** It hardcoded `Par::new(0)`. A fleet sweep asking for serial
  erosion would have silently run sixteen threads per worker and measured contention it never asked
  for — the same shape as the `-NoAffinity` error recorded below.
- **`erosion_stage` ignored `ctx.par`**, hardcoding `Par::new(0)` a second time. Fixing only the
  first would have looked like it worked: erosion came back at 22.8s under `--threads 1`, against
  76.7s once the stage honoured it. **A flag that changes nothing is the failure mode to check for
  first** — 22.8s was indistinguishable from the threaded run, which is what gave it away.

`throughput.ps1 -Driver map` then runs K concurrent `chain --no-score --threads 1`. Size 4500:

| workers | wall | maps/hour | scaling | efficiency |
|--:|--:|--:|--:|--:|
| 1 | 158.3s | 22.7 | 1x | 1x |
| 2 | 156.0s | 46.2 | 2.04x | 1.02x |
| 4 | 173.9s | 82.8 | 3.65x | 0.91x |
| 8 | 241.8s | **119.1** | 5.25x | 0.66x |
| 12 | 379.8s | 113.8 | 5.01x | 0.42x — **paged** |

**Read the caveats before the numbers.** The box had 11.2 GB free, so the guard costed at most 5
workers and `-Force` overrode it: K=8 and K=12 were over budget and K=12 **paged**, which makes its
row a measurement of swap. Eight `claude` processes were live and the contamination guard fired.
One round, so the spread column is empty. Every worker also reports FAILED, which is the walk's exit
code carrying the three pre-existing stage failures — the maps were generated, the tally is not a
run failure.

**What survives all that.** Scaling is *linear to K=2* (1.02x efficiency) and still 0.91 at K=4 —
nothing like the bus wall `cost` hits immediately. Peak observed is **119 maps/hour, already 1.7x
the 70.8 this file recorded**, and it is still climbing where memory stopped it. Against the
bandwidth ceiling — 957 GB per map over a 50.6 GB/s bus is 18.9s, so ~190 maps/hour — K=8 sits at
63% of the wall, on a box that could not hold enough workers to reach it.

**So the binding constraint for maps/hour is RAM, not bandwidth**, at 1.53 GB per worker against 31
GB total. That inverts the ordering for this goal: peak live per map is worth more than any further
compute win, and EXPO — which only lifts a ceiling nothing is touching — is worth nothing here.

**Re-run on a quiet box with the full 31 GB free before quoting any of this to two significant
figures**, and add rounds. The shape is trustworthy; the numbers are not.

## The memory profile, and why peak turned out to be the wrong thing to chase

Prod has 64 GB. At the measured 1.73 GB per map that is ~37 workers against 16 cores, so **peak RSS
does not bind there at all** — the K≤5 ceiling above is this 31 GB dev box, not the target. That
retires peak as a throughput lever and leaves the profile useful for one thing instead: **churn,
which is compute.**

`chain --profile --no-score` under `--features memprofile`, size 4500:

| order | stage | carried | added | peak |
|---|---|--:|--:|--:|
| 53 | GenerateRailBranching | 348.3 MB | **1.39 GB** | **1.73 GB** |
| 21 | GenerateErosion | 224.4 MB | 827.6 MB | 1.03 GB |
| 146 | GenerateErosionSplat | 391.9 MB | 432.2 MB | 824.1 MB |

Erosion's 827.6 MB is the declared footprint and structural — `worldgen-lab mem` prices it at 800.4 MB
for `Keep::HEIGHT_ONLY`, of which `flux` is 256 MB and `velocity` 128 MB, both accumulators that
cannot shrink (PERF-EROSION §14). There is nothing to win there.

**The churn column found the real thing, and it was not in either of those rows.**
`GenerateRailTerrain` churned **9.35 GB in 11 454 allocations** — 6x the next-worst stage and
~816 KB an allocation. `terrain_carve::HeightMap::push` was `self.dst = self.src.clone()`, a fresh
33.6 MB allocation, and `GenerateRailTerrain` pushes once per rail per smoothing loop. `pop` copies
back and leaves the buffer alone, so the allocation was pure waste — every push faulted in 33.6 MB
the allocator had just been handed back.

Reusing the buffer when it is already the right length:

| | before | after |
|---|--:|--:|
| order 57 churn | 9.35 GB | **132.8 MB** (70x) |
| order 57 run | 2.3s | **2.0s**, 3.84x -> **4.48x** vs the game |
| walk churn | ~25 GB | **15.86 GB** |

**Acceptance needed a stage run, not the walk.** Both carve stages sit at IDENTITY boundaries at
size 1000 — the walk's `35 / 47 / 2 / 5 / 3` is unchanged and *proves nothing about this change*.
`worldgen-lab stage --order 57 --size 4500` scores it from its own boundary against the real capture:
**`height EXACT (33570818 bytes)`, `Rail EXACT (37 paths, 3162 nodes)`, bit-exact.** Tests 419+5.

### `GenerateRailBranching` — it was `monuments.json` a fourth time

**The verdict below was "not worth optimising" and it was wrong.** It is kept in full because the
two dead hypotheses are the instructive part, and because stopping one probe short of the answer is
the failure this file keeps recording.

The stage's 1.39 GB of `added` and 2.71 M allocations were attributed by bracketing `mem::churn()`
across its phases — the same instrument that found `powerline_layout::connects`:

```
  [probe] setup + read_rails             4.3 MB          422 allocs
  [probe] create_rail_costmap            1.4 MB            1 allocs
  [probe] PathFinder::new                1.4 MB            1 allocs
  [probe] rail_connect_points         1419.5 MB      2713011 allocs      <-- all of it
  [probe] junction_nodes                 0.0 MB            8 allocs
  [probe] find_path (total)             16.0 MB           83 allocs      <-- the pathfinder
  [probe] smoothen + placement           0.0 MB           16 allocs
```

**One line, 100% of the bytes and 100% of the allocations, and the pathfinder is 83 allocs.**
`rail_connect_points` calls `monumentdump::read`, which was `read_to_string` + parse over the
1.09 GB `monuments.json` — the 1.09 GB string plus the `Value` tree is the 1.42 GB, and the tree
nodes are the 2.71 M. Switching that one reader to `json::deflated_file` + the existing
`parse_skipping`, which is what every other reader of that dump already does:

| | before | after |
|---|--:|--:|
| order 53 `added` | 1.39 GB | **383.7 MB** |
| order 53 peak | 1.73 GB | **732.0 MB** |
| **walk peak live** | **1.73 GB** | **1.03 GB** |
| walk churn | 15.86 GB | 14.84 GB |

`deflated_file` is memoised on the path, so in a walk the other twenty-odd readers have already paid
for it and this one is free; a *standalone* `stage --order 53` run is ~0.3s slower because it pays
the streaming deflate alone. **`GenerateErosion` is now the peak holder at 1.03 GB, which is its
declared structural footprint — the walk is at its floor.**

Acceptance: `stage --order 53 --size 4500` is `placement EXACT` / `Rail EXACT`, tests 419+5, and the
monument score stream on `4500-1337-ue` is byte-identical to baseline (555/555, 16248/16248,
20448/20448, 15867/15867 draws; 57/57 scores).

### What the two dead hypotheses cost, and why they are kept

It held the peak (1.39 GB `added`, 2.71 M allocations) and is the only managed stage the port loses
to, so it was the obvious next target. Probed with `stage --order 53 --size 4500`, which scores it
from its own boundary: **2.168s run against the game's 1.948s, `placement EXACT`, `Rail EXACT`.**

**Two hypotheses, both wrong, both cheap to kill.**

`find_path_reversed` opens by clearing `visited` — 16.8 M cells, **67 MB memset per pathfind call**,
which reads like the whole problem. Doubling the clear measured it at **2.436s, so the clear is
0.27s — 12%**, not the stage. (It also prices the call count: ~60 pathfinds, not hundreds.)

The other 88% is the A* itself, and its cost is `heap_add`: `IntrusiveMinHeap` is a **sorted singly
linked list**, so each insert walks it — O(n²) over the open set. `order(item)` is loop-invariant in
that walk and recomputed per step, which looked like a free halving of the loads. Hoisting it
measured **2.183s against 2.168s — nothing.** The compiler already had it. Reverted, because a
comment claiming a win that is not there is worse than no comment.

Both hypotheses were about the **compute**, and on the compute they are right: the stage is 2.1s
against the game's 1.9s because `IntrusiveMinHeap` is O(n²) in both, and a binary heap would change
the expansion order. That part of the verdict stands — there is no compute win here.

**What it got wrong was concluding from the compute to the memory.** The 1.39 GB was never the
pathfinder, and one more probe — the one that bracketed churn per phase instead of timing per
hypothesis — found it immediately. **Time attributes time; only the allocator attributes
allocations.** Reaching for the timing probe twice in a row on a question whose evidence was a byte
count is the mistake, and it is the third time in this file that `monuments.json` has been the
answer to something that looked like an algorithm.

## The box has one throughput number, and how you slice it does not matter

`scripts/perf/throughput.ps1` at size 4500, re-run 2026-09-04 after §12B and §12C. Each worker runs
`cost` — base layers, erosion, river layout, which is the **seed-disqualification** pipeline and not
a full map — so this is candidates/hour, not maps/hour.

| configuration | wall | candidates/hour | efficiency |
|---|--:|--:|--:|
| 1 worker x 16 threads | 23.1s | 155.8 | 1x |
| **2 workers x 16 threads** | 42.6s | **169.0** | 0.54x |
| 3 workers x 16 threads | 64.0s | 168.8 | 0.36x |
| 4 workers x 1 thread | 112.4s | 128.1 | 0.75x |
| 8 workers x 1 thread | 184.5s | 156.1 | 0.46x |
| 12 workers x 1 thread | 273.9s | 157.7 | 0.31x |

**Every arrangement converges on ~156-169.** One process using all sixteen threads, two processes
using all sixteen each, and twelve single-threaded processes all land within 8% of each other. That
invariance is the bandwidth wall stated as a throughput number: the box has one bus, the pipeline is
92% erosion, and erosion is on its compulsory traffic floor (PERF-EROSION §14). Arranging the same
traffic differently cannot move it, which is the same conclusion §10's thread-scaling sweep reached
from the other side.

**Updated 2026-09-12: the wall moved to ~189 candidates/hour.** The invariance above is real and the
inference from it — "arranging the same traffic differently cannot move it" — is still right. What
was wrong is the premise that the traffic was fixed: PERF-EROSION §18 stops simulating the deep
ocean, takes 957 GB to 678 per map, and `throughput.ps1 -Driver cost -Freeze 10` measures K=2 at
37.5/38.9s against 49.0/49.3s over interleaved rounds, i.e. **1.29x**, 146.5 -> 188.7 candidates/hour.
The bus is still the wall; it is a wall one map-worth of traffic further out. Everything below about arrangement not mattering still holds against it.

So the sizing answer is **two 16-thread workers**, which also gives the best single-candidate latency
of the configurations that reach the ceiling. Nothing above K=2 buys anything, and beyond K=3 the
per-worker 876 MB starts costing L3 as well.

**A measurement error worth recording.** The first threaded run came back at 88.0s for one 16-thread
worker — indistinguishable from the 84.1s single-threaded row — and read as "threads buy nothing".
The script pins each worker to a **single logical core** (`Get-AffinityMask`), which is right for the
`-Threads 1` fleet it was written for and wrong for anything else. `-NoAffinity` is required whenever
`-Threads > 1`, and it took the row from 88.0s to 23.1s. A near-perfect agreement between two arms
that should differ is a bug signal, not a finding.

**The box was not quiet.** Four `claude` processes were live and the script's contamination guard
fired; `-Force` overrode it. Spreads of 1-5% across rounds say the effect survives, but re-run on a
quiet box before quoting these to two significant figures.

## Open, and measured rather than suspected

- ~~`monument search` is 3.2s … there is no known waste in it.~~ **Closed — 68% of its candidates
  never read a distance.** 2.7s at size 1000 and 5.7s at 4500 now; see the funnel section above.
  What is left there is the game's own gate chain in the game's own order.
- The cold loads are ~2.5s together: `monuments.json` 1.68s, `assetrules` ~0.8s, `dungeonrules`
  ~1.1s. `memchr` for the scan and `memmap2` for the read are the targeted fix; a faster JSON parser
  is not, because the bytes it would parse fast are already gone.
- `Value` trees are most of the remaining 3.23 GB of churn. Removing them means typed
  deserialization, which the dumps' varying vintages make a project rather than a patch.
- The walk still reads 677.5 MB of snapshots to score. Irrelevant at 5% — do not optimise it.

Those four are size 1000. At 4500:

- **A 4500 capture with `MAPX_PLACEMENT_MATRIX`** is what makes any of the 4500 timings scoreable.
  Nothing else on this list can be validated there until it exists.
- `GenerateRailBranching` — 0.90x and 1.39 GB, both now the worst of any managed stage. It uses the
  shared `stagekit/pathfinder.rs`, and 1.40 GB of churn against 1.39 GB of peak says allocate-and-hold
  rather than bandwidth. **Probe it before fixing it.** Worth ~0.7 GB of peak and nothing in
  throughput on this box, which is now core-bound.
- ~~The four `RustNative.dll` stages are 6.0s against 1.67s.~~ **Closed — it was two readers, not the
  generators.** They are 1.86s against 1.67s now; see the section above.
- ~~**`splat accumulate` costs 75.8 ns/elem at 4500 against 20.1 at 1000 — the one per-element
  degradation across the size change nobody has attributed.**~~ **Closed 2026-09-11 at 87.69 ->
  60.35 ns/elem, −31%**, stage 1.517 s -> 1.150 s, bit-exact over three reps. It was neither a gate
  nor bandwidth: it was **per-cell scalar overhead in a 16.8 M-iteration loop**, and both halves are
  the kind of thing that hides because each is a few nanoseconds.

  **Nesting the loops — 87.69 -> 69.87.** The body indexed flat and recovered `x = index % res`,
  `z = index / res`: two integer divisions by a *runtime* divisor, which strength reduction cannot
  fold into the increment the loop already has. Nesting also makes `norm_z` per-row instead of
  per-cell, and `norm_x = (x - 0.5) / res` — only `res` distinct values — is now tabulated beside
  the `columns` table that was already being built. Four divisions per cell became a load.

  **Reading one cell as one cell — 69.87 -> 60.35.** The first gate called
  `get_topology_radius_norm(.., 0.0)`. At radius 0 the disc's six bounds all collapse onto the
  centre and `disc_reach(0, 0)` admits only `dx == 0`, so it ORs exactly the cell
  `get_topology_norm` returns directly — same value, after an extent multiply, six `index` calls and
  a `sqrt` to rediscover it.

  Same cells in the same order, so the write sequence is unchanged — which matters here because
  `add_splat` accumulates and float addition is not associative.

  Still open below 60 ns/elem: the 8 m `CLIFF_RADIUS` walk (~37 cells, dated at roughly a third of
  the loop), `concavity_factor`'s five reads, and the five `powf` calls on surviving cells. **The
  cell funnel has never been counted** — do that before assuming which. It is `GenerateErosionSplat`'s whole
  cost and the stage's 1.29x is the weakest ratio of any large managed row. A 3.8x per-element
  regression on the same code is the `size-gates-disable-fast-paths` signature, so read the gates
  before assuming bandwidth. If it is neither, the loop's gates (`angle`, the topology discs,
  `concavity_factor`) read nothing the loop writes — only `add_splat` touches `splat` — so a parallel
  pure pre-pass over the gates feeding a serial apply over survivors is bit-identical by construction.
  **Measure the ns/elem first; the parallel split is the fix for a cost that is real, not for a gate
  that is off.**
- **Erosion tiling — PERF-EROSION §11.** The only change on this list that moves maps/hour, because
  it is the only one that removes memory traffic. Everything else rearranges who waits for the bus.
- A `chain --no-score` mode, so a throughput measurement stops carrying 10.57 GB of harness reads
  per map.

## Two thirds of a map is single-threaded — measured 2026-09-11

The walk's own table says erosion is the big stage. The process counters say something else. Size
4500, `chain --no-score`, wall from `Stopwatch` and CPU from `Process.TotalProcessorTime`:

```
wall        67.56 s
cpu total   269.61 s
parallelism 3.99 cores average of 16
```

Three of 49 stage files touch `par` at all — `erosion`, `erosion_splat`, `cliff_topology`. Summing
the table by that split:

| | wall | share |
|---|--:|--:|
| parallel-capable | 22.72s | 34.5% |
| **single-threaded** | **43.23s** | **65.5%** |

So `GenerateErosion` is **32% of the wall and 78% of the CPU-seconds** (209.5 of 269.6), and the
other two thirds of the walk runs on one core. That splits the throughput question in two, and the
two answers are different:

- **Single-map latency** has a floor of 43.2 s no matter how many cores the box has.
- **Per-box maps/hour** is bounded by the bus at ~190. At the fleet setting (`--threads 1`) the
  CPU ceiling is ~480 maps/hour, so cores are not close to binding.

**The consequence for this list: making serial stages faster does not add maps/hour while the bus
binds.** It cuts latency and it cuts the CPU each map costs, which matters on a box with a worse
core-to-GB/s ratio — but the only lever that moves the fleet number is still traffic. Rank serial
work accordingly, and do not quote a placer win as a throughput win.

**What came off it, same day.** Both blocks were attacked with the same method — print the funnel,
read what the gate chain is actually paying for, then remove redundant work rather than overlap it:

| | before | after | |
|---|--:|--:|--:|
| 114 + 116 `PlaceCliffsUniform` | 11.2s | **5.5s** | one disc asked 112 times — PERF-PLACERS |
| `PlaceMonuments` (43, 100 the largest) | 4.9s | **3.0s** | the GJK lower-bound prune, above |
| 33 `PlaceRiverObjects` | 1.6s | **1.0s** | the `assetrules` merge — below |
| **walk, single-threaded total** | **43.23s** | **~35s** | **−19%** |
| walk, port compute | 66.0s | 59.5-61.0s | |

**Read the rows, not the totals.** `GenerateErosion` was never touched today and drifted
**21.0 -> 22.7 -> 23.2 -> 23.9 s** across the four walks — monotonically, which reads like the box
heating up under a long run of heavy jobs rather than anything in the code. That +2.9 s is larger
than two of the three wins above, and it is why the port-compute column spans a range: the third
walk landed at 59.5 s and the fourth, with strictly *more* optimisation in it, at 61.0 s.

Every figure in the table is a per-stage row from the same driver, and each was confirmed against an
isolated `stage --order` run, interleaved, minimum of three reps. **Score a stage change that way and
use the walk only to check nothing else moved** — on this box the walk total has a noise band wider
than most single-stage wins, and it misled three separate times in one session.

### The `assetrules` merge — four of five siblings contribute nothing

`PlaceRiverObjects` is 1.6 s at **0.08x** the game, the only row in the walk where the port loses,
and it is the first `assetrules::locate` caller — so it pays the whole five-sibling merge and every
later consumer gets it free from the memo. Timed per candidate at 4500:

| sibling | read | absorb | prefabs | **contributed** |
|---|--:|--:|--:|--:|
| `1000-12345-footprint` | 257ms | 0.0ms | 371 | 371 |
| `rules-12345-1000-dungeon` | 258ms | 42.8ms | 371 | **0** |
| `rules-1337-4500-assets2` | 271ms | 43.4ms | 384 | **13** |
| `rules-4242-1000-dungeon` | 247ms | 44.1ms | 346 | **0** |
| `rules-4242-4500` | 271ms | 46.1ms | 384 | **0** |

**1.05 s of the 1.5 s parses 128 MB to discover four files had nothing to add**, and `absorb`'s
O(n·m) `by_name` scan — the obvious suspect — is 176 ms of it. Splitting one `read` further:
slurp 12 ms, parse 105 ms, **build 85 ms**, drop ~45 ms.

`build` was `entry.get(key).array().to_vec()` for nine rule arrays per prefab — a deep copy of most
of the file out of a tree dropped on the next line. `json::Value` grew `take`/`into_array` and the
reader moves instead: **order 33 1.560 s -> 0.884 s, −43%**, bit-exact, min of three reps.

Two things deliberately NOT done, both for reasons worth keeping:

- **Gating siblings behind a cheap index parse** would skip three files outright, but a partial
  prefab or folder listing is a silently wrong placement rather than an error, so the coverage test
  has to be exactly right. Worth ~0.4 s of a 59 s walk. Not taken.
- **The same `to_vec` in `monumentdump`** looks identical and is not worth fixing: the profile
  splits that reader as read 1.73 s / parse 0.16 s, so the clone is inside the 0.16 s. The cost
  there is the streaming deflate, which is the RAM trade recorded above — pattern-matching the fix
  across the two readers would have optimised the wrong 9%.

**In production none of this should happen at all.** `MAPX_ASSET_RULES` names one file and skips the
sibling scan; the merge exists because dev captures are partial. One file is ~180 ms.

### The deflation is now cached across processes — 3.1 s of every map

`rules read` (1.9 s) and `grid: read rules` (1.3 s) were the two largest passes left, and **neither
is parsing**: the profile splits the first as read 1.92 s / index 0.05 s / parse 0.19 s. Both are
`json::deflated_file` stripping `prefabAttribute` out of `monuments.json` (1.09 GB) and
`dungeonrules.json` (662 MB). That memo is *per process*, so a fleet re-derives the same ~95 MB of
deflated text for **every map it generates**.

`deflated_file` now keeps its result under `<temp>/mapx-deflate/`, keyed on a hash of the path and
the skip list, stamped with the source's length and mtime:

| | cold | warm |
|---|--:|--:|
| `rules read` | 1.9s | **101ms** |
| `grid: read rules` | 1.3s | **175ms** |
| walk, port compute | 55.0s | **51.1s** |
| walk, single-threaded | 33.06s | **29.23s** |

**The stamp is length-and-mtime, not a content hash**, and that choice is the whole risk: hashing
1.09 GB is the cost the cache exists to remove. It is sound because `traces/` holds committed
captures nothing in the port writes — the same assumption the in-process memo already rested on —
and `MAPX_NO_DEFLATE_CACHE=1` turns it off while hand-editing a dump. Entries are written to a
pid-unique temporary and renamed, so a reader cannot see a partial entry and two racing writers
cannot interleave; losing the rename race is ignored, because the winner's bytes are the same bytes.

Costs ~95 MB of temp per trace collection. Acceptance was the full set, because a stale or truncated
entry would be a wrong map rather than a slow one: tests 419+5, and the monument score stream
**byte-identical** — 555/555, 16248/16248, 20448/20448, 15867/15867, scores 57/57.

Still open on the serial path: `PlaceCliffs` @110 at 3.9 s, which the disc memo did not touch
because its scale ladder asks a different disc each rung.

**A measurement warning that cost an hour here.** The walk total is too noisy to A/B a 5 s stage
win against: the run that confirmed the placer fix came back at 65.1 s against a 66.0 s baseline,
because `GenerateErosion` — untouched — drifted 21.0 s to 22.7 s in the same pair of runs. The
per-stage rows showed the real change (7.0 s → 3.0 s and 4.2 s → 2.8 s). **Score a stage change with
`stage --order`, interleaved and taking the minimum; use the walk only to check nothing else moved.**
