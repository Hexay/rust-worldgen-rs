# The cliff and decor placers — where the remaining time is

> **Read this as history.** The shares and timings below are the game's, from a build-286 capture,
> and the port's own costs have since changed: `PlaceCliffsUniform` now runs its searches ahead in
> parallel batches and confirms them serially (0.6 s and 1.6 s for the two stages at 4500), and
> `PlaceDecorUniform` draws and probes in parallel. The section
> headed "The site loop is NOT parallel" describes the game's loop, not the port's.

39% of a size-4500 generation. Written as the scouting pass — what the four classes do, why they cost
what they cost, what a port can and cannot parallelise, and what has to be captured before any of it
can be scored. **All four classes are now ported and exact**; the sections below carry their own
"superseded" notes where an earlier reading was wrong. See docs/history/PORT-STATUS.md §B for the count.

Read from ILSpy 9.0 output of `RustDedicated_Data/Managed/Assembly-CSharp.dll` (build 286). Short
excerpts are verbatim; larger bodies are described in prose and pinned by hash to the decompiled
member, with the port's Rust as the statement of exact arithmetic. Field values are from `traces/4500-1337/stages.jsonl` — **not** from the decompiled
defaults, which are wrong for every stage that matters (`ObjectDistance` defaults to `10` in the
class and is `1.5` in the scene).

## The four classes, and what each costs

Both columns are `ms` summed from one `stages.jsonl` per size, so the shares are internally
comparable; the run totals are 321.9 s and 20.4 s. `docs/spec/STAGE-GRAPH.md`'s 4500 column is a *different*
run and its figures do not match these — do not mix the two.

| class | stages | 4500 ms | share | 1000 ms | share | shape |
|---|--:|--:|--:|--:|--:|---|
| `PlaceCliffsUniform` | 2 | 96 233 | 29.9% | 4 532 | 22.2% | multi-resolution grid, 112 orientations per site |
| `PlaceDecorUniform` | 10 | 18 075 | 5.6% | 1 968 | 9.6% | single grid, 1 orientation per site |
| `PlaceCliffs` | 2 | 9 798 | 3.0% | 76 | 0.4% | random retries, recursive socket chaining |
| `PlaceDecor{White,Value}Noise` | 8 | 1 460 | 0.5% | 50 | 0.2% | negligible |

For scale, `GenerateErosion` in the same run is 79.8 s / 24.8%. **The two `PlaceCliffsUniform`
stages cost more than erosion does**, and no one has read them until now.

## Why they are expensive

`PlaceCliffsUniform.Process` is a grid scatter run at eight resolutions, an integer level halving
`128, 64, … 1`, with a spacing of `ObjectDistance` times the level.

<!-- spec: Assembly-CSharp/PlaceCliffsUniform#Process @ 37a2cf790076 -->
Each level walks the whole terrain rectangle (`TerrainMeta.Position` to `Position + Size`) in
float accumulators, rows along z outside and columns along x inside, both restarting from the
terrain origin at every level. Per site, in this order:

1. Two `SeedRandom.Range` draws in `±ObjectDithering` — x first, then z — added to the grid point.
2. The dithered point is normalised with `TerrainMeta.NormalizeX` / `NormalizeZ`.
3. One `SeedRandom.Value` draw, the pivot roll.
4. The prefab array is `BubbleSort`ed — at every site, ahead of the filter, whether or not
   anything was placed since the last one.
5. Only if `FilterMode` has `SpawnFilterMode.PivotPoint`: `Filter.GetFactor` at the normalised
   point, and the site is skipped when the factor squared is below the roll.
6. `GetHeight` once for the site, then the placement attempt per prefab in sorted order.

All three draws happen before any test, so every site consumes exactly three whatever becomes of
it. The grid, the draws and the sort are `Grid`, `draw` and `Walk::visit` in
`worldgen/src/stages/cliffs_uniform/walk.rs`; the float narrowing of the accumulators and the
width of the squared-factor compare are `narrow` and `pivot_rejects` in
`worldgen/src/stagekit/placer.rs`.

The finest level dominates the count, and the geometric series adds a third:

| stage | `ObjectDistance` | finest grid | total sites |
|---|--:|--:|--:|
| Cliffs Hills | 3.0 | 1500² | **3.0 M** |
| Cliffs Hills Small | 1.5 | 3000² | **12.0 M** |
| Coastal Rocks (`PlaceDecorUniform`) | 1.0 | 4500² | **20.3 M** |

Per accepted site the inner work is a 112-orientation search — `j` over `0,4,8,12`, `k` over
`0,2,…,12`, and both mirror signs — each running five short-circuited checks
(`ApplyTerrainFilters`, `ApplyTerrainAnchors`, `ApplyTerrainChecks`, `ApplyWaterChecks`,
`ApplyEnvironmentVolumeChecks`), and it does **not** stop at the first success: it keeps the highest
`pos.y` over all 112.

`ObjectDithering` is `0` for all three of the expensive stages, so the two `Range` draws return
zero and the sites land exactly on the grid. They still consume the seed — see below, that is what
makes the port parallelisable.

## The site loop is NOT parallel — corrected 2026-09-01

An earlier revision of this document claimed the site loop was embarrassingly parallel because the
draw count per site is fixed. **The draw count is fixed and the loop is still sequential**, and the
reason is not the RNG:

```csharp
World.AddPrefab(...)  ->  World.SpawnPrefab(...)
    prefab.ApplyTerrainPlacements(position, rotation, scale);
    prefab.ApplyTerrainModifiers(position, rotation, scale);
```

Every accepted placement rewrites the topology, height and splat maps **before the next site is
evaluated**, and `TerrainMap<T>` allocates `src = (dst = new NativeArray<T>(...))` — the read buffer
and the write buffer are the same array until someone calls `Push()`, and no placer does. So the
write is visible immediately.

For `decor/coastal_rocks` this is most of the answer. Its pivot filter excludes `Decor` topology,
two of its 94 `TerrainFilter`s exclude it too, and it carries six `TerrainTopologyAdd` modifiers —
so the first rock placed poisons a disc for everything after it. Measured, size 1000, order 125:

| | sites past the pivot | placed |
|---|--:|--:|
| port without the modifiers | 739 591 | **2 804** |
| port with `TerrainTopologyAdd` only | 733 357 | **18** |
| port with `TopologyAdd` + `HeightSet` | **734 338** | **20** |
| game | 734 338 | 20 |

A port that skips the modifiers over-places by 140x. This is the single most important structural
fact about these stages and it was not visible from reading the placer alone. Adding
`TerrainHeightSet` closed the last row: heights reach the decision indirectly, through `GetNormal` →
`DecorAlign`'s rotation → the 94 rotated filter offsets.

What *is* still parallel is everything before the first acceptance — but it is speculation, not
independence: a fan-out has to be able to redo every site downstream of a placement. That was built
and measured, and it does not pay; see the rejected list for the numbers and for why the "almost all
of the work" half of this claim was wrong.

## The draw stream is fixed-count, which is still worth having

**Every site consumes a fixed number of draws from the stage stream, whatever the checks decide.**
Three for `PlaceCliffsUniform` (two `Range`, one `Value`), four for `PlaceDecorUniform` (the extra
is `array.GetRandom(ref seed)`), and all of them are drawn *before* the `continue`. Nothing
downstream touches the stage seed: `BubbleSort` is an insertion sort with no randomness
(`prefab/order.rs`), and `ApplyDecorComponents` draws from a *position-derived* seed rather than the
stage stream (`prefab/decor_component.rs` header, already established by the monument work).

So the RNG state at site *k* is `seed₀` advanced by `3k`, and the site *positions* can be generated
in one cheap serial pass — 36 M draws for Cliffs Hills Small, order of 100 ms — independently of
the expensive per-site work. That is what makes speculative evaluation possible at all, even though
the placements themselves chain through the maps.

Two further serial dependencies, on top of the modifiers:

- **`prefab.SpawnedCount++` feeds `BubbleSort`.** The prefab walk order at site *k* depends on how
  many spawns happened at sites *< k*, so the *choice* of prefab is order-dependent even though the
  geometry is not.
- **`PlaceCliffs` is serial by construction.** It draws inside the accepted branch
  (`PlaceMale`/`PlaceFemale` recurse and consume the stream) and mutates its own loop counter
  (`i++` per chained placement). Port it for correctness; at 9.8 s it is not where the time is.

Beyond parallelism, one transformation is available that is exactly equivalent and that the game
does not do: **`array.BubbleSort()` runs at every site, before the filter, and no rejected site
reads the array.** Its result depends only on `(priority, SpawnedCount)`, which changes only on a
spawn. Sorting only when a spawn has happened since the last sort removes ~12 M sorts from Cliffs
Hills Small and cannot change the output.

## The funnel — measured 2026-09-01

`probe/PlacerCounters.cs` counts the five short-circuited `Prefab.Apply*` calls per stage; the
counts are the funnel, since each is only reached when the one before it passed. `task probe:run --
-Placers` writes `placer-counters.json`. Size 1000, seed 12345:

| order | folder | sites | past pivot | past filters | past anchors | placed |
|--:|---|--:|--:|--:|--:|--:|
| 113 | `decor/cliff_hills` | ~148 k | 1 055 152 | 85 423 | 2 142 | 137 |
| 115 | `decor/hill_cliffs_small` | ~593 k | 1 558 368 | 339 879 | 4 074 | 500 |
| 125 | `decor/coastal_rocks` | 1 000 000 | 734 338 | 20 | 20 | 20 |

Read the `PlaceCliffsUniform` rows against the 112 orientations per accepted site: order 115 reaches
`ApplyTerrainFilters` 1.56 M times over ~593 k sites, so **~2.6 orientations per site on average** —
roughly 14 k accepted sites, about 2.3%, each running its 112. So *both* earlier hypotheses were
partly right, in a specific ratio: the pivot rejects ~97.7% of sites cheaply, and the surviving
2.3% generate 1.56 M orientation evaluations of which 78% die on the first check.

`getFactor` is a mixture and is deliberately not in the table: it counts `SpawnFilter.GetFactor`
from the pivot test *and* from inside every `TerrainFilter`. Its value is what prices the filters —
order 125 does 2 953 710 calls, of which 1 000 000 are the pivot, so the remaining 1.95 M over
734 338 `ApplyTerrainFilters` calls is **2.66 filters evaluated per call out of 94**. The
short-circuit is doing nearly all the work.

`applyWaterChecks` equals `applyTerrainChecks` on every row, which is what an empty rule array looks
like — confirmed independently below.

**Timings from a counted run are not comparable.** The counters are Harmony postfixes on methods
called tens of millions of times; order 125 reports 8 539 ms against 1 496.7 ms uncounted. Take
timings from an `-AllStages` trace and ratios from a `-Placers` one.

## The prefabs — captured 2026-09-01

`probe/DecorDump.cs` writes `decor.json`: **107 prefabs across 20 folders**, every folder any cliff
or decor placer loads, with the same record shape as `monuments.json` so `monumentdump::read` reads
both. What it settles:

| rule array | carried by |
|---|---|
| `terrainFilters` | 16 of 20 folders — up to **94 per prefab** on `coastal_rocks` |
| `terrainAnchors` | 11 folders; **none** on `coastal_rocks`, so its anchors are a constant pass |
| `terrainChecks` | **zero prefabs** — `ApplyTerrainChecks` is a constant pass for all decor |
| `waterChecks` | **zero prefabs** |
| `environmentVolumeChecks` | 16 prefabs: `cliff_coastal`, `cliff_jutting`, `cliff_jutting_arctic` |
| `placeCliffParameters` | **zero prefabs** — PlaceCliffs' own fields apply to every prefab |
| `decorSocketMale`/`Female` | `cliff_coastal` only, all 8 — the chaining PlaceCliffs needs |

Two of these change the plan. `prefab/terrain_checks.rs` asserts no prefab in the game carries a `WaterCheck`; that
was established from the monument survey alone and **now holds across all 107 decor prefabs too**.
And the three expensive stages — `cliff_hills`, `hill_cliffs_small`, `coastal_rocks` — carry no
`environmentVolumeChecks`, so the one unported gate does not block any of them.

`decorComponents` are `DecorScale` (61), `DecorAlign` (52), `DecorRotate` (34), `DecorSwim` (23),
`DecorFlip` (4), `DecorOffset` (1). All are ported except **`DecorFlip`**, which is on
`v3_arid_rock_formations` only — a `PlaceDecorValueNoise` stage worth 26 ms at 4500. `prefab/decor_component.rs`
errors on an unknown `$type` rather than skipping it, so that stage stops loudly.

## The ground truth already exists

An earlier `docs/history/PORT-STATUS.md` said the cliff and decor placers had "no captured trace". That was wrong,
and it held the work back:

```
traces/4500-1337/prefabs.json   31 181 placements with category "Decor"
                                100 distinct prefab ids
                                13 contiguous blocks, disjoint id sets per block
```

Each entry carries prefab id, position, rotation and scale, and they are appended in
`World.AddPrefab` order, which is stage order. The blocks line up with the stage list — the
14 591-placement run of 7 ids is `decor/coastal_rocks`, the 8 976-run of 4 ids is one of the cliff
hills stages. Resolving id → folder needs the bundle manifest the viewer's `rustmap-assets` already
reads, and after that **every cliff and decor stage is scorable offline against a trace that has
been on disk since July.** No new game run is needed to start.

And the pre-stage state exists too, at every stage boundary, in **`traces/1000-12345-all2`** — an
`-AllStages` capture that has been on disk since July and that this document previously overlooked:

```
snapshots/113-PlaceCliffsUniform-in   height, biome, topology, splat, alpha, water,
snapshots/115-PlaceCliffsUniform-in   placement, landmarks.json, paths
snapshots/117..159-PlaceDecorUniform-in
```

`-in` boundaries are `same-as.txt` pointers to the previous stage's output (`MAPX_SNAPSHOT_DEDUP`);
`verify::snapshot_dir` follows them. The stage orders are identical between that trace and a
`-Placers` one — checked, all 263 records agree on type and `ResourceFolder` — so the two compose:
maps from one, funnel and prefabs from the other. That is what `worldgen decor` did; since
consolidation the placers run through the stage registry, as `worldgen-lab stage --order N`.

The only thing still missing is the RNG draw stream, which would localise a divergence to a site
rather than to a placement. With the funnel counters it has not been needed yet.

## Ranked

| # | change | expected | status |
|---|---|---|---|
| 1 | Probe counters for the reject/accept split | decided everything below | **done** — `PlacerCounters.cs` |
| 2 | Capture the decor prefab rules | the one missing port input | **done** — `DecorDump.cs`, 107 prefabs |
| 3 | Port `PlaceDecorUniform` | 18 s of the 4500 run | **done** — bit-exact, orders 121/123/125 |
| 4 | `TerrainHeightSet` (+ `TopologySet`, `PlacementBlocked`) | finished #3 for the big stages | **done** — `prefab/terrainmodifier.rs` |
| 5 | Port `PlaceCliffsUniform` over the same machinery | 96 s of the 4500 run | **done** — bit-exact, orders 113/115 |
| 6 | Hoist `BubbleSort` out of the reject path | exactly equivalent; 99.9% of sites | **done** — see below |
| 7 | Bound `GetTopologyRadius`'s rows instead of predicating them | 2.2x on order 113 | **done** — `sample::disc_reach` |
| 8 | Port `TerrainSplatSet` / `TerrainSplatRemove` | closes the last modifier gap | **done** — all six modifiers ported |
| 9 | Score the map write-back against the `-out` snapshots | found #10 within a minute | **done** — `cli::placer::score_maps` |
| 10 | The `World.AddPrefab` rotation round trip | the one remaining differing cell | **done** — `quat::add_prefab_euler_round_trip` for the modifiers, `add_prefab_round_trip` for the spawned transform; every listed cell closed |
| 11 | Port `PlaceCliffs` | correctness only, 9.8 s | **done** — orders 109/110/111/112 all exact, see below |
| 12 | Speculate-and-confirm fan-out across the site loop | threads | **rejected** — measured, see below |
| 13 | Hoist the 112 `Quaternion.Euler` candidates out of the site loop | guessed "most of order 114" | **done, and the guess was wrong** — 5.8%, see below |
| 14 | Require `--seed` on `cliffs`/`decor`/`cliffchain` | a silent wrong answer | **done** — `cli::args::SEEDED` |
| 15 | Stop the disc walk on the first forbidden cell | presence needs no full OR; 72% of calls reject | **done** — `sample::get_topology_radius_norm_until` |
| 16 | Memo the disc on its integer bounds | the 112 orientations ask one question | **done** — `Sampler::disc`, 2.40x / 1.53x |

### The maps are checked now, not just the decisions

The funnel and the placements only prove the port made the same *choices*. `score_maps` compares the
height, topology, splat and placement maps against the stage's own `-out` snapshot, which is the only
check that reaches the splat arithmetic at all — nothing downstream of a splat write feeds back into
these stages' gates, so orders 113 and 123 passed for weeks while *skipping* `TerrainSplatRemove`
and `TerrainSplatSet` entirely.

With all six modifiers ported, and the `eulerAngles` round-trip below: **every map byte-exact on
orders 113, 115, 123 and 125**. That is 2 097 152 splat bytes, 1 050 625 height cells,
262 144 topology cells and 262 144 placement cells per stage.

### The `eulerAngles` round-trip — closed, then split

`World.AddPrefab` does `rotation = Quaternion.Euler(rotation.eulerAngles)` before `SpawnPrefab`, so
the modifiers see a round-tripped rotation while `prefabs.json` records the original. That round trip
is lossy, and it was the diagnosis for every cell this document ever had open: one height cell at
order 125 (of 1 050 625), eight at 126 and three at 124 (of 16 785 409), and one splat byte at
order 134 (of 33 554 432). Every **decision** matched throughout — only the map writes saw it.

Reading it out of `UnityPlayer.dll` closed all of them at once. See docs/spec/NATIVE-READING.md for the
addresses and the branch structure.

**Corrected 2026-09-02 — there are two round trips, not one.** `World.SpawnPrefab` calls
`ApplyTerrainPlacements` and `ApplyTerrainModifiers` **before** `prefab.Spawn`, so those see the raw
un-normalised local rotation; only the spawned `Transform` is normalised, because Unity's transform
rotation setter normalises on assignment. So:

- `quat::add_prefab_euler_round_trip` (`unity/quat.rs:215`) — Euler only, used by
  `terrainmodifier::apply_all` and `terrainplacement::apply_all`.
- `quat::add_prefab_round_trip` (`unity/quat.rs:193`) — Euler *plus* normalise, used only by the
  spawned-transform oracle (`placer/oracle.rs:119`).

Decor orders 123/125 are bit-exact under that split. **The differing cell at order 125 was never a
defect in Unity's native `eulerAngles` decomposition** — anything reasoning from that framing is
reasoning from a superseded claim.

The chain the diagnosis rested on was right: a modifier's world point is
`pos + rot * (worldPosition * scale)`, so `rot` reaches `at.y`, which is `NormalizeY`'d into the
`SmoothStep` target and truncated by `Float2Short` — an ulp in `rot` changes the stored short only
where the product crosses an integer.

The rejected alternative stands as the lesson: with N = 1 differing cell, any `Float2Short`/
`SmoothStep` respelling passes by luck. Reading the native code was the only oracle strong enough.

### The `BubbleSort` hoist

`ArrayEx.BubbleSort` is a stable insertion sort keyed on priority then `SpawnedCount`, and
`PlaceCliffsUniform` calls it on every site *before* the pivot filter. `SpawnedCount` only changes on
a placement, and on an already-ordered array the sort performs no writes — so it is skipped unless a
placement has happened since the last one. Measured: **99.916% skipped at order 115** (593 251 of
593 752) and 99.907% at order 113, both still bit-exact. `prefab::order::bubble_sort` returns whether
it moved anything so the equivalence is checkable rather than assumed.

### Measured at size 4500 — 2026-09-01, and the first time these were scored there at all

`decor.json` holds prefab *asset* properties — bounds, filters, anchors, priority — so it does not
vary with world size and the one `-Placers` capture at 1000 answers for 4500 too. `--rules PATH`
names it explicitly; it is **not** a fallback that searches sibling traces, which is the mistake
PORT-STATUS §G.2 records costing 15 s a stage.

| order | class | folder | sites | port | game | | maps |
|---|---|---|--:|--:|--:|--:|---|
| 114 | `PlaceCliffsUniform` | `cliff_hills` | 3 000 234 | **8.29s** | 34.04s | 4.1x | **all four exact** |
| 116 | `PlaceCliffsUniform` | `hill_cliffs_small` | 12 000 090 | **5.76s** | 27.55s | 4.8x | **all four exact** |
| 126 | `PlaceDecorUniform` | `coastal_rocks` | 20 250 000 | **2.96s** | 16.93s | 5.7x | **all four exact** |
| 124 | `PlaceDecorUniform` | `coastal_rocks_large` | 32 400 | **0.05s** | — | — | **all four exact** |

**Every placement decision is exact at 4500**: 5507, 12665, 238 and 20 placements, all 100%. Both
`PlaceCliffsUniform` stages are byte-exact on all four maps — 16 785 409 height cells, 4 194 304
topology, 33 554 432 splat, 4 194 304 placement. That is a much stronger result than the size-1000
run, because the site counts are 5-20x larger and the maps 16x.

The `PlaceDecorUniform` stages read 8 height cells of 16 785 409 out at order 126 and 3 at order 124
before the `eulerAngles` round-trip below was ported, each one quantisation step, with every decision
already exact. It scaled with area exactly as one cell at size 1000 predicted, and porting the round
trip took all eleven to zero — which is what confirmed the diagnosis over a spelling error in the
height write.

### The orientation table — 5.8%, and it does not explain order 114

`Quaternion.Euler((m * k), 0, (l * j))` in the orientation search takes **only loop constants**: `j`
and `k` come from the two static rotation arrays, `l` and `m` are the mirror signs, and no site,
prefab or sampler reaches any of them. All 112 candidates are therefore the same for the whole
stage. `cliffs_uniform::orientations` builds them once — `black_box` on the arguments, so LLVM
cannot fold the half-angle trig in double precision (the `unity/quat.rs` gotcha) — and the four nested
loops collapse to one walk of that table.

Measured on order 114 at 4500, two pinned binaries run **interleaved**, five reps each, minimum per
arm: **8.80 s → 8.29 s, 5.8%.** Order 116 is unchanged at 5.75 s, which is consistent with the
funnel — `hill_cliffs_small` lets ~2.6 orientations per site through against `cliff_hills`' ~7, so
its time is in the pivot, not the search. All twelve scoring runs across the two arms and both
stages report **bit-exact on all four maps**, which is what "the arguments are constants" has to
mean.

A blocked run — three reps of the base arm, then three of the new one — read this as 15.5%. It is
not: the base arm caught a contended window (spread 10.94-14.58 s against the new arm's
9.25-9.67 s). Interleaving is the fix, and the minimum is still the statistic. This is the third
time in this repo that a blocked A/B has overstated a placer or erosion result.

**The negative half matters more.** 112 transcendental constructions per prefab per surviving site
looked like the obvious bulk of order 114 and it is 6% of it. Where the other 8.3 s goes is still
unmeasured — this stage has never had a `--profile`-style split, and every guess made about a stage
in this repo without one has been wrong (`GenerateErosionSplat`'s angle sweep at 4%,
`GenerateRailLayout`'s cost in a JSON loader). Instrument before optimising it further.

### The other 8.3 s was one disc asked 112 times — closed 2026-09-11

Taking the section above's own advice. The stage prints its funnel now, the same five-column shape
the decor placers already had, and two numbers fell out of it immediately:

| order | sites | decor | filters | anchors | checks | placed | ns/site |
|--:|--:|--:|--:|--:|--:|--:|--:|
| 114 | 3 000 234 | 135 399 | 15 164 688 | 4 270 676 | 57 141 | 5 507 | 2 268 |
| 116 | 12 000 090 | 250 303 | 28 033 936 | 9 214 858 | 94 461 | 12 665 | 341 |

**`filters / decor` is exactly 112.0 on both**, so every prefab visit runs the whole orientation
table, and the 6.7x gap in cost per *site* is a funnel difference — order 114 reaches a prefab on
4.5% of its sites against order 116's 2.1% — not a per-call one.

Then a dump of what those filters actually are, which is the part that made the fix obvious. Every
`TerrainFilter` on every prefab in both folders carries `CheckTopologyRadius` (6.29–29.3 m, not the
flat 15 m an earlier section quotes), `TopologyAny = ANY`, `TopologyAll = 0`,
`TopologyNot = 0x2f6d90`, `BiomeType = ANY`, `SplatType = ANY`, `CheckPlacementMap = false`,
`CheckTerrainBounds = false`. Every branch of `SpawnFilter.GetFactor` except one is inert. **The
entire cost of both stages is a single predicate**: does the disc contain any of Beach, Ocean,
Oceanside, Monument, Road, Swamp, Lake, Lakeside, Offshore, Rail or Building?

Two changes follow from that, and both are exact rather than approximate:

**1. Stop the walk on the first forbidden cell.** `TopologyNot` asks about *presence*, which a
prefix of the OR settles; `TopologyAny` and `TopologyAll` ask about absence, which needs every cell.
So `factor` hands the scan a stop mask exactly when those two tests are inert, and takes the full
walk otherwise — the condition is written at the call site, not assumed by the scanner. 72% of the
43.2 M calls are rejects, and they now stop at the row that decided them.

**2. Memo the disc on its integer bounds.** The orientation table is *tilts* — Z of 0/±4/±8/±12°
and X of 0/±2/…/±12°, never yaw — and a `TerrainFilter`'s `worldPosition` has `y = 0` on every one
of these prefabs. Tilting a ≤20 m horizontal offset by ≤12° moves its (x, z) projection under 0.5 m,
and a topology cell at size 4500 is 2.2 m. So the 112 orientations mostly ask for the *same disc*:
measured **5.86 distinct keys per 112 calls on order 114 and 2.90 on order 116**, a 19.1x and 38.6x
collapse. The key is every input the walk reads — the six bounds, the radius, and the stop mask —
so equal keys mean an identical walk over identical cells.

| order | before | + early exit | + memo | |
|--:|--:|--:|--:|--:|
| 114 | 6.883s | 4.991s | **2.872s** | **2.40x** |
| 116 | 4.093s | 3.786s | **2.677s** | **1.53x** |

Minimum of three interleaved reps; all nine runs bit-exact on all four maps, and **the funnel
counters are identical before and after**, which is the control that says the stage made the same
decisions and only paid less for them.

**Where the memo lives is the whole safety argument.** It is a field on `Sampler`, which holds
`topology` as a shared reference — so no `&mut` to the map can exist while the cache does, and the
borrow checker proves no entry can go stale. A `thread_local` would have been less invasive and
wrong: any of the dozen topology writers would silently poison it. The cost of that choice is that
`Sampler` is now `!Sync`; `cliff_topology` and `erosion_splat` shared one across workers and now
build one each, which is eight references.

**One self-inflicted trap, caught before it shipped.** A cache on a hot path taxes every caller that
cannot hit it. `GenerateErosionSplat` asks for a *zero-radius* disc once per cell, 4.2 M times, so
it would have paid a scan and an insert on every query to learn nothing. One-cell discs bypass the
memo, and the stage measures 1.517 s against 1.5 s before — no regression.

The scoreboard this leaves: these two stages are now **11.3x and 10.1x the game** (32.4 s and
26.9 s traced), against 4.1x/4.8x when the section above was written.

### `PlaceCliffs` @110 — the dart loop is innocent, and the env scan was 11%

3.6 s at 4500, the largest serial placer left after the two `PlaceCliffsUniform` stages came down.
Its funnel, and its sibling's, which is the whole argument:

| order | darts | pivot | height | slope | decor | placed | time |
|--:|--:|--:|--:|--:|--:|--:|--:|
| 110 `Coastal Cliffs` | 2 024 890 | 116 695 | 18 890 | 1 015 | 2 021 | 124 | **3.62s** |
| 112 `Coastal Cliffs Small` | 2 024 969 | 113 314 | 15 930 | 3 105 | 6 202 | 44 | **0.21s** |

Same folder, same dart count, near-identical gate funnels — and 112 does *more* downstream work
while running **15.7x faster**. So none of the 3.6 s is the 2 M-dart rejection path, which is where
anyone would look first. The cost is in the socket chain, which the module doc already names as
"the whole of what is left".

**`Scene::check` was a linear scan of all 6 812 volumes**, called from the bottom of the chain's
four-deep nest: 48 355 calls, **329 394 260 volume tests** at order 110 against 8 153 964 at 112 —
a 40x gap matching the 15.7x in time. It now has a uniform x/z grid (`envvolume::Grid`), which is
exact rather than approximate: cells list every volume whose AABB touches them, candidates are
visited in ascending volume index so `Hit` and `Undecided` name the volume they always named, and
only `queryable` volumes carrying `bounds` are indexed because the rest can never be an answer.

**329 394 260 -> 77 979 tests, 4 224x. And 3.620 s -> 3.217 s, 11%.** Both stages bit-exact on all
four maps.

That gap is the lesson: 329 M iterations *sounds* decisive and is about 0.4 s, because the loop is a
`continue` on two flag tests over a contiguous `Vec` — perfectly predicted and prefetched, a few
cycles each. **An iteration count is not a cost; it is a cost only once multiplied by what an
iteration does.** The grid is kept anyway — it is bit-exact, it is a real 0.4 s, and it removes a
term that grows with scene size — but it is not the answer to this stage.

**Where it actually is: 39 935 422 nest iterations.** Counted per level rather than guessed:

| order | searches | iters | past pivot | past slope | past anchors | reach env | placed |
|--:|--:|--:|--:|--:|--:|--:|--:|
| 110 | 609 388 | **39 935 422** | 9 089 270 | 7 995 678 | 205 137 | 48 341 | 124 |
| 112 | 3 672 | 245 316 | 69 634 | 66 926 | 3 822 | 1 184 | 44 |

163x the iterations of its sibling, at **~80 ns each**. The gate order is already right: the pivot
runs first and kills 77%, and only 0.5% survive to the anchors. Nothing is evaluated out of turn and
nothing is recomputed that a profiler can see.

**The obvious hand-optimisation measured zero.** `prefab.local_scale * ladder` and
`Quaternion.Euler(0, k*j, 0) * parentRot` are invariant across the five `OFFSETS`, so the inner loop
looked like it was repeating trig 5x more than needed. Hoisting both: **3.226 s against a 3.252 s
baseline, counters byte-identical, bit-exact — i.e. nothing.** LLVM already licm's them out. The
code is back in the game's shape, because a transcription port has no reason to diverge from the C#
for a win that does not exist. *This is the second hand-hoist in this repo to measure zero* (the
first was `heap_add`'s `order(item)` in `GenerateRailBranching`); assume the compiler has it unless
a measurement says otherwise.

**So this stage is at its floor for a faithful port.** 40 M pose evaluations at 80 ns is 3.2 s
against the game's 22.6 s, and the iteration count *is* the algorithm — `Process` searches 70 poses
per candidate per ladder rung and takes the first that survives. Reducing the count means changing
which cliff is placed. The only waste found here was the env-volume scan, worth 0.4 s.

### `--seed` is required now, because omitting it scored 0.036% instead of failing

`cliffs`, `decor` and `cliffchain` take the world seed as `--seed`, and it reaches `decor::apply`
through a *position-derived* stream rather than the stage stream — so omitting it does not crash or
produce an empty run. Order 114 at 4500 with the seed left off places 5534 prefabs against the
game's 5507, reports **2 / 5507 placements exact (0.036%)**, and writes maps whose height and
topology planes are byte-identical while splat and placement differ. Every usage line already listed
`--seed N` as mandatory; `cli::args::SEEDED` now enforces what they claimed, for the five commands
that document it. `scripts/verify/verify.ps1` passes it on both commands it uses.

### `PlaceCliffs` at 4500 — closed 2026-09-02

**Superseded.** This section previously read "`PlaceCliffs` is blocked at 4500" and concluded the
class was "unportable at the size that matters until the scene volumes are captured". Both instances
did panic — *"a dart survived every ported gate…"* at retry 18 792 of 2 025 000 for order 112 and
11 307 for order 110 — but the cause was not the scene volumes.

The root cause was a C# **static-initialiser ordering bug**: `min_rotation = rotation_delta` is
declared *above* `rotation_delta = 10`, and static field initialisers run in declaration order, so
the `.cctor` reads 0. **`min_rotation` is 0, not 10** (`place_cliffs/cliff_chain.rs:54`; confirmed against
`traces/286-12345-1000/statics.json`, which records `min_rotation 0` alongside `rotation_delta 10`).
With that fixed all three instances are exact:

| order | placements |
|--:|---|
| 109 | 4/4 |
| 110 | 124/124 — `ApplyTerrainAnchors` goes 325 → 7 996 020, matching the game |
| 112 | 44/44 |

**20.1 s of the game's 4500 run, no longer excluded from any end-to-end estimate.**

### Measured — size 1000, single-threaded, ported vs the game

Game figures from `1000-12345-all2`; a counted (`-Placers`) trace inflates timings ~3-6x and is never
a valid baseline.

| order | class | folder | sites | game | port | |
|---|---|---|--:|--:|--:|--:|
| 113 | `PlaceCliffsUniform` | `cliff_hills` | 148 872 | 1 138.5 ms | 0.36 s | 3.2x |
| 115 | `PlaceCliffsUniform` | `hill_cliffs_small` | 593 752 | 1 119.9 ms | 0.23 s | 4.9x |
| 121 | `PlaceDecorUniform` | `coastal_rocks_large_arctic` | 1 600 | 58.2 ms | 0.004 s | — |
| 123 | `PlaceDecorUniform` | `coastal_rocks_large` | 1 600 | 31.3 ms | 0.003 s | — |
| 125 | `PlaceDecorUniform` | `coastal_rocks` | 1 000 000 | 1 496.7 ms | 0.24 s | 6.2x |

### `GetTopologyRadius` was order 113's whole problem

113 started at 5 436 ns/site against 115's 418, on *fewer* filter and anchor calls than 115 — so the
cost was not the site walk, the anchors or the modifier discs. It was `CheckTopologyRadius`, which is
**15 m** on `cliff_hills`'s `TerrainFilter`s and 3.5 m on `hill_cliffs_small`'s. `GetTopologyRadius`
walks the bounding square of that disc per call, so 113 was evaluating its predicate about
**1.0 billion** times (1 055 152 calls x a 31x31 box) against 115's 100 million.

The rewrite is exact rather than approximate. `(dx*dx + dz2) as f32 > limit` is monotone
non-decreasing in `|dx|` — the sum is an exact integer and `as f32` is monotone — so a row's passing
cells are exactly `|dx| <= reach`, and the predicated inner loop becomes an unpredicated OR over a
contiguous slice. `sample::disc_reach` estimates `reach` with a `sqrt` and then re-tests the boundary
with the original comparison, so the `sqrt` cannot introduce an error; the game itself runs this as a
Burst job (`GetTopologyRadiusJob`), which is why its two stages cost the same and the port's did not.

**0.79 s -> 0.36 s on order 113, and it also took order 125 from 0.26 s to 0.24 s.** Still bit-exact
on all five stages, with `disc_reach` pinned against the literal predicate over 400 radii x 91 rows
x 121 columns.

### `PlaceCliffs` — all instances exact

The fourth class, and the only one that is not a grid walk: it throws 100 000 random darts at size
1000 and walks a *scale* ladder at each, then chains cliffs socket-to-socket. `worldgen-lab stage
--order 111` replays it (`worldgen cliffchain` before consolidation). Order 111 is **bit-exact** — all five funnel rows (1600 / 1600 / 9 / 0 / 0) and all four
maps. Orders 109, 110 and 112 are exact too; see the 4500 section above for what was blocking them.

**Superseded:** this section previously stated "Order 109 is not portable from a snapshot", on the
grounds that it reaches `ApplyEnvironmentVolumeChecks` (5 calls, `!EnvironmentManager.Check(obb,
Type)` against the *scene's* registered underground and train-tunnel volumes) and the recursive
socket chain (4 placements), neither of which a snapshot can answer. The volume checks are captured
now (`env_volumes.json` / `env_volume_checks.json` in `traces/1000-12345-dungeon`) and the class is
ported end to end.

**`score_placements` needed fixing for this stage — twice.** Both `PlaceCliffs` instances load
`decor/cliff_coastal`, and `prefabs.json` records ids, not stage orders, so order 111 was scored
against order 109's four placements. The first fix summed `addPrefab` over earlier counter rows with
the same folder, and carried two defects of its own: `earlier_placements` silently returned **0**
when `placer-counters.json` was absent, and only the *start* of the slice was bounded, never its
length — so a folder's first loader compared against every loader's placements, and order 110
reported failure while being bit-exact. Replaced by `cli::placer::folder_window`
(`worldgen/src/cli/placer.rs:323`), which bounds both ends and errors on every unanswerable case
rather than defaulting.

### Rejected

- **Speculate-and-confirm fan-out across the site loop.** Built, measured, reverted. The design is
  sound and was verified bit-identical at 1, 2, 4 and all cores: plan sites serially (pure RNG, no
  map reads), answer every site's pivot in parallel against the maps as of the block start, then
  walk the block in order and recompute the pivot only for sites whose cell a placement has since
  written. Correct — and pointless, because **the pivot is not the bottleneck in any of these
  stages**:

  | stage | sites | past pivot | |
  |---|--:|--:|--:|
  | 125 `coastal_rocks` | 1 000 000 | 734 338 | **73%** |
  | 115 `hill_cliffs_small` | 593 752 | 13 914 | 2.3% |

  At order 125 the reject path is a quarter of the work, so parallelising it changes nothing
  (0.23 s serial, 0.27 s on all cores — the plan buffer costs more than the fan-out saves). At order
  115 the 2.3% that *pass* do 112 orientations each — 1 558 368 filter evaluations — and that is the
  bulk, all in the serial confirm walk: 0.24 s at one thread, 0.24 s on all cores. At order 113 the
  speculation actively hurt (0.37 s serial to 0.76 s, recovered to 0.38 s only by threading) because
  its 20 m modifier discs dirty most of the map, so nearly every pivot is computed twice.

  Two lessons worth keeping. First, an earlier draft of this document asserted "97.7% of sites reject
  at the pivot" as if it were true of the family; it is true of `PlaceCliffsUniform` and false of
  `PlaceDecorUniform`, and that error is what motivated the whole design. Second, a block sized in
  *rows* rather than sites cost 500 ms in pool barriers alone at size 1000 — the same `rain`
  pathology docs/perf/PERF-EROSION.md records.

  **Superseded.** This bullet used to end "what would actually pay is the same trick one level in:
  speculate the *orientation search* for a block of pivot-passing sites". The premise was right —
  the orientation search is the bulk — and the design was unnecessary. The 112 visits do not need
  speculating across threads because they are not 112 different questions: they are one disc query
  asked 112 times, and a cache answers it serially for 2.40x. See "The other 8.3 s was one disc
  asked 112 times". Measure what the repeated work *is* before building machinery to overlap it.

- **Explicit AVX2 for the disc OR-reduce.** Integer `|` is associative so it is trivially safe, and
  it measured **3%** (0.36 -> 0.35 s). The rows are ~31 cells, so one 16-wide block fires and the
  autovectoriser was already handling the fold. The row-bound rewrite above was the entire win.
  Reverted; do not re-attempt without first widening the rows.

The headline for the speed goal: **erosion is at parity with the game and these are not.** Burst
already vectorises the erosion kernels, which caps what a port can win there — the port is 64.3 s
against 65–80 s across the two traced runs (`docs/perf/PERF-EROSION.md`). The placers are plain managed C#:
virtual dispatch per check, a sort per site, one thread, and 20 M sites of which almost all are
rejected on a topology bit. That is the shape a Rust port is best at, and it is 39% of the run
against erosion's 25%. The largest remaining speed win in the project is here, not in erosion.
