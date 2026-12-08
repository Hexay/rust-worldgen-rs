# Which seeds and sizes are worth capturing

> **History (build 287, moved from `docs/status/` 2026-12-08).** Every trace named here is deleted. A capture plan for the current target starts from [TARGET-BUILD](../status/TARGET-BUILD.md) and the stage table, not from this. The closing "has never run" note is contradicted by the row that records the run.

Measured 2026-09-02 on `lane-seeds` (branched at `stages-next` f5aed39). Every number here is from
a run on this machine today. No server was started and no capture was taken: two `RustDedicated`
processes belonging to another session were live throughout, and the disk was at 14.9 GB free when
this began (25 GB by the end). Everything below is derived from what is already on disk, from
`ilspycmd` against the dedicated-server assemblies, or from the offline layer generator.

This is the third file in the set and it answers a different question from the other two:

- [COVERAGE-287.md](COVERAGE-287.md) — what the corpus already proves.
- [CAPTURE-GAPS.md](CAPTURE-GAPS.md) — what a capture must *carry* (probe flags, dump contents).
- **this file** — which *seed and size* would make a stage do something, and what it costs.

## Headline

**The eleven instances that are NOMOVE at both sizes are, with one exception, not a corpus
problem.** Nine of them have no layer oracle at any seed or size, by construction. The tenth
(`PlaceMonuments` "Mountains") is gated at `MinWorldSize = 5000`, and a capture where it *does*
place already exists. The eleventh is the first `ProcessProceduralObjects` frame, which runs before
anything has been placed.

The corpus gaps that remain are about **probe flags and build skew**, not about seeds — with two
genuine seed/size exceptions, both cheap:

1. no build-287 fixture for `GetNormal` / `GetHeight` / `river walk`, because the only attempt
   scoped the samplers to `GenerateRiverLayout` at size 1000, where **there are no rivers**;
2. `mountain-1337-5000` was taken without `MAPX_SNAPSHOT_FULL`, so Mountains has no `alpha` oracle.

## 1. The eleven NOMOVE-at-both instances, with the measured reason

`scripts/capture/coverage.py` (new, §6) reports five of these directly against `4500-1337-connect`; the
1000-only rows come from the same script against `1000-12345-all2`.

| instance | why it does not move | which seed/size fixes it |
|---|---|---|
| `PlaceMonuments` **Mountains** @11 | **`MinWorldSize = 5000`**, and `PlaceMonuments.Process` returns on `World.Size < MinWorldSize` *before* `Prefab.Load` — decompiled, Assembly-CSharp build 287, line 157 | **size ≥ 5000, any seed.** Already captured: `traces/mountain-1337-5000` |
| `ProcessProceduralObjects` @1 | it is the **first** stage in the list (order 0 is its `shouldRun`); nothing has been placed yet, so there is no procedural object to process. The second instance (@172/@173) moves `height alpha` / `height topology water alpha` at both sizes | none — the class is already exercised by its second instance |
| `GeneratePowerlineTopology` @91/@92 | `Process` is **empty**. Registered as a tripwire (`stages/powerline_topology.rs`) | none |
| `GenerateTerrainMesh` @161/@162 | copies finished maps into `World`'s dictionary; writes no terrain state | none — its oracle is `world_map` vs `layers/terrain.bin` |
| `GenerateTextures` @351/@7220 | six `World.AddMap` calls; the `.map` writer | none — its oracle is `worldgen-lab mapfile` |
| `GenerateRailMeshes` | builds Unity meshes | none — needs a mesh oracle |
| `GenerateRoadMeshes` | builds Unity meshes | none |
| `GenerateRiverMeshes` | builds Unity meshes | none |
| `GenerateWireMeshes` | builds Unity meshes | none |
| `CollateTrainTracks` | builds Unity meshes | none |
| `PlaceMonumentsOffshore` @147/@148 | spawns two oil rigs over open ocean and writes no layer at either size | none — its oracle is the spawn dump, and it already passes on 2 spawns |

So of eleven, **one** is answered by a size and it is already answered. The brief's premise that a
large group is waiting on seeds does not survive measurement.

### The one thing Mountains still lacks

`traces/mountain-1337-5000/snapshots/*/` holds `height biome topology splat placement` and **no
`water.bin` or `alpha.bin`** — the run did not set `MAPX_SNAPSHOT_FULL=1`. Mountains claims `alpha`,
so a fifth of its claim has never been scored. COVERAGE §1's 470/21/421-byte residual is measured on
the four layers that are there.

Note also that `TargetCountWorldSizeMultiplier` for Mountains is **flat 1.0 from 1000 to 6000** and
`TargetCount` is 1, so *no* seed and *no* size places more than one mountain. A second capture buys
an independent sample of the same residual, not more of it.

## 2. Every size gate in the pipeline, measured

`MinWorldSize` on a stage's own fields, read out of `4500-1337-connect/stages.jsonl` — these are the
only six non-zero values in the whole stage list:

| order | stage | instance | MinWorldSize |
|--:|---|---|--:|
| 11 | `PlaceMonuments` | Mountains | **5000** |
| 13 | `PlaceMonuments` | Canyons | 4500 |
| 17 | `PlaceMonuments` | Lakes | 4000 |
| 19 | `PlaceMonuments` | Oasis | 4000 |
| 47 | `GenerateRailRing` | Rail Ring | 4250 |
| 67 | `GenerateRoadRing` | Road Ring | 4000 |

**Mountains is the only gate above 4500.** Nothing else is unlocked by going past the size the
corpus already has, which is why a size-5000 world buys exactly one extra instance.

The rail and road rings gate their whole chains: at size 1000 `GenerateRailRing` is a no-op, and
every rail stage after it (@51 @53 @55 @57 @77 @85) is therefore NOMOVE. That is six registered
instances that no size-1000 seed can ever reach.

### Rivers are a size gate too, and the threshold is measured

`GenerateRiverLayout` is bit-exact in the port, so it can be run offline against layers this machine
generates. Seed 1337, `worldgen-lab rivers` over the offline base layers:

| size | 1500 | 2000 | **2500** | 3000 | 3500 | 4000 | 4500 |
|---|--:|--:|--:|--:|--:|--:|--:|
| rivers | 0 | 0 | **1** | 2 | 3 | 3 | 4 |

And at size 1000 there are **no rivers at any of nine seeds tested** (1, 5, 11, 1000, 2020, 9999,
12345, 65535, 1000000). So the five river instances (@23 @25 @27 @29 @33) plus `River Rocks` @143
are a hard size gate, not a seed gate, and the cheapest world that exercises them is **2500**.

## 3. Biomes: the one place where the seed, not the size, is the block

The offline generator is bit-exact against the capture, so a candidate world's biome and topology
maps can be measured before it is captured:

```
worldgen-lab layers --seed 12345 --size 1000 --truth traces/1000-12345-all2/snapshots
  height EXACT · biome EXACT · topology EXACT · splat EXACT
```

`scripts/capture/biomecensus.py` (new, §6) reads those layers and reports `GetBiomeMaxType` per cell,
restricted to the `Mainland` topology bit — the whole-map fraction is meaningless because 88% of a
size-1000 world is ocean.

| world | Mainland cells | Arid | Temperate | Tundra | Arctic | **Jungle** |
|---|--:|--:|--:|--:|--:|--:|
| seed 12345 @1000 (the corpus) | 30 075 | 4 892 | 8 330 | 13 676 | 3 177 | **0** |
| seed 1337 @4500 (the corpus) | 2 356 947 | 615 544 | 730 728 | 371 820 | 392 154 | 246 701 |
| **seed 1000 @1000** | 44 501 | 15 264 | 13 646 | 10 986 | 1 109 | **3 496** |

**The corpus's only size-1000 world has no jungle on land at all** — all 31 909 of its jungle cells
are ocean. That is the measured reason `Jungle Swamps` @15, both `PlaceJungleVines` frames
(@163 @164) and the unported `Jungle Ruins` / `Small Rock Formations Jungle` are NOMOVE at 1000
while they move at 4500.

Scanning 32 seeds at size 1000 with the same script, **seed 1000 is the only one where every
biome-scoped filter in the stage list admits at least one cell.** Its candidate counts against the
base layers, next to the corpus's seed:

| instance | seed 12345 @1000 | seed 1000 @1000 |
|---|--:|--:|
| `PlaceMonuments` Jungle Swamps | **0** | 3 184 |
| `PlaceMonuments` Jungle Ruins | **0** | 3 422 |
| `PlaceDecorValueNoise` Small Rock Formations Jungle | **0** | 3 459 |
| `PlaceJungleVines` Place Vine Trees (×2) | **0** | 3 184 |
| `PlaceDecorUniform` Cliffs Jutting | 8 365 | 15 799 |
| `PlaceMonuments` Arctic Bases / Ice Lakes | 2 753 | 812 |
| `PlaceDecorUniform` Shore Ice | 430 | 372 |

Twelve of the 32 seeds scanned — 7, 13, 42, 99, 100, 777, 1234, **1337**, 4321, 31337, 54321,
777777 — have **zero `Mainland` cells** at size 1000 and are worthless as capture candidates. The
corpus's own 4500 seed is one of them, so "re-run 1337 at 1000 for a cheap pair" is a trap.

**Caveat on the candidate counts, stated once.** They are computed on the *base* layers, so a
`TopologyNot: Road` term rejects nothing there that it would reject at the stage's real order — the
count is an upper bound. A filter whose *positive* term names only late-written bits (`Roadside`,
`River`) cannot be answered at all and the script prints `n/a` rather than 0. A 0 that is not `n/a`
is conclusive: no later stage clears a `TopologyNot` bit or changes which biome a cell is.

## 4. What a capture actually costs, measured

| capture | on disk | files | stage-list frames | worldgen wall time |
|---|--:|--:|--:|--:|
| `1000-12345-all2` (full snapshots @1000) | **0.81 GiB** | 968 | 92 | 26.8 s |
| `4500-1337-connect` (full snapshots @4500) | **13.14 GiB** | 1025 | 93 | 273.3 s |
| `mountain-1337-5000` (`MAPX_SNAPSHOT=PlaceMonuments@11`) | **0.51 GiB** | 17 | 7 | 38.8 s |
| `rules-1337-4500-assets2` (`MAPX_ASSET_RULES=*`, no snapshots) | **0.26 GiB** | 16 | 93 | 360.6 s |
| `1000-12345-placers` (no snapshots) | **0.26 GiB** | 17 | 92 | 211.3 s |

`worldgen wall time` is the sum of `ms` over the stage-list records — the generation itself, not the
server boot around it. The `*-server.log` files carry no usable timestamps, so total process wall
time is not recoverable from them; the file mtime span within a trace (7–37 s) measures only the
flush at the end.

**One boundary snapshot, by size** — and this is the number that decides everything:

| size | height res | splat res | one `-out` directory |
|--:|--:|--:|--:|
| 1000 | 1025 | 512 | 8.8 MB |
| 4500 | 4097 | 2048 | 137 MiB (with `water` + `alpha`) |
| 5000 | 4097 | 2048 | 104 MiB (that capture omitted `water` + `alpha`) |

`height_res` is `closest_pow2(size).min(4096) + 1` and `splat_res` is
`next_pow2(size/2).min(2048)`, so **every size from 3000 to 6000 has identical layer resolutions.**
A size-5000 capture costs exactly what a size-4500 one costs — there is no disk argument for
staying at 4500, only the argument that the existing 4500 trace is already scored against.

`MAPX_SNAPSHOT` takes a comma-separated class list and accepts `Class@order`, so a targeted capture
costs `2 × boundaries × the number above`, minus whatever `MAPX_SNAPSHOT_DEDUP` collapses. That is
why `mountain-1337-5000` is 0.51 GiB and not 20 GiB.

## 5. The recommended matrix, in order

Every entry is sized against the numbers in §4. Marginal gain is stated in **registered instances
that stop being vacuous**, which is the only number that moves docs/status/COVERAGE.md's headline.

| # | capture | size | seed | probe flags | disk | new non-vacuous instances |
|--:|---|--:|--:|---|--:|---|
| 1 | **dungeon component sweep** | 4500 | 1337 | `MAPX_ASSET_RULES=*` (with the `dungeonComponents` walk), no snapshots | **0.26 GiB** | unblocks `GenerateDungeonGrid` + `GenerateDungeonBase` (2 instances, `height topology splat alpha` and `topology`) |
| 2 | **build-287 sampler fixture** | **2500** | 1337 | `MAPX_NORMAL_TRACE` + `MAPX_HEIGHT_TRACE`, `*_STAGE=GenerateRiverLayout`, no snapshots | **~0.1 GiB** | re-bases `GetNormal`, `GetHeight` and `river walk` off build 286 (3 harness rows) |
| 3 | **Mountains, with alpha** | 5000 | 1337 | `MAPX_SNAPSHOT=PlaceMonuments@11`, **`MAPX_SNAPSHOT_FULL=1`** | **~0.6 GiB** | completes the only claim Mountains has never been scored on |
| 4 | **build-287 monument gates** | 4500 | 1337 | `MAPX_MONUMENT_SCORE`, `MAPX_MONUMENT_TRACE` — **blocked on a probe fix, see below** | ~0.7 GiB | re-bases 10 selection oracles off build 286 |
| 5 | **second world at size 1000** | 1000 | **1000** | `MAPX_SNAPSHOT=*`, `MAPX_MONUMENT_RULES=0` | **0.81 GiB** | 3 (`Jungle Swamps`, both `PlaceJungleVines`) — all three already proven at 4500, so this is regression insurance, not coverage |
| 6 | **complete build-287 `.map` at 4500** | 4500 | 1337 | let `WorldSerialization.Save` finish before killing | ~0.05 GiB (the `.map` alone) | 0 instances; closes CAPTURE-GAPS §5 |
| 7 | full pipeline at 5000 | 5000 | 1337 | `MAPX_SNAPSHOT=*` | **13.1 GiB** | 1 (Mountains) over #3, plus a second independent world for the 44 already-proven rows |

**Order 1–3 first because they are 1 GB together and each closes something no other capture can.**
Number 7 is last on purpose: it costs as much as the entire existing 4500 trace and, given #3, buys
one instance that #3 already buys. It would not fit today — a 13.1 GiB capture against 25 GB free
means deleting `traces/4500-1337-all` (14 GB, superseded by `-all2` and `-connect`) first.

### Two preconditions that are not captures

- **#4 cannot be spent until `MonumentScoreTrace` is fixed.** Measured in the logs: on build 287
  it prints `monument score: anchors not found (GetDistanceInfo -1, score store -1, pos False, rot
  False, scale False, prefab False) — running unpatched` and then `wrote 0 candidates` for every
  order. That is why `traces/287-ue-1337-4500`'s four `monument-scores-*.bin` are 0 bytes. The same
  line appears in `mountain-1337-5000`'s log. On build 286 (`4500-1337-gates2`) it prints
  `gate at score local 42, best local 28` and writes 78 932 candidates. **Another capture on the
  current probe produces another 0-byte file.**
- **`traces/1000-12345-linuxgate` failed for a size reason, not a probe reason.** Its log shows
  `normal trace`/`height trace` scoped to `GenerateRiverLayout` — at size 1000 that stage produces
  no rivers and therefore samples nothing, which is why `heights.bin` and `normals.bin` are 0 bytes.
  Hence size 2500 in #2.

### What is NOT on this list, and why

- **The ~20 unported `PlaceDecor*` / `PlaceCliffs*` instances need no capture.** CAPTURE-GAPS §1
  (dated 2026-09-01) lists them as blocked on prefab rule data; §6 says that closed, and this is the
  confirming measurement. `traces/rules-1337-4500-assets2/assetrules.json` holds 61 folders / 384
  prefabs including every folder those stages name — `decor/cliff_coastal` (8 prefabs, 10
  `terrainModifiers` each), `decor/cliff_hills` (10), `decor/cliff_jutting{,_arctic}` (4+4),
  `decor/coastal_rocks{,_large,_large_arctic}` (5+5+5, up to 76 modifiers and 173 filters each),
  `decor/hill_cliffs_small` (7), `decor/iceberg` (5), `decor/v3_ice_sheets` (9), `v3_shore_ice` (3),
  `v3_rock_formations{,_large,_small,_river}`, `v3_arid_rock_formations`, `v3_road_vehicles{,_snow}`,
  `resource/vine_swinging`. **They are blocked on porting effort, not on a capture.**
- **The `mountain` folder's rules are already captured** even though the game never loads them below
  size 5000. `MonumentDump` patches the placer and loads `ResourceFolder` itself, so
  `traces/rules-12345-1000/monuments.json` carries 5 `mountain` prefabs with their anchors — at size
  1000, where `Process` returns before `Prefab.Load` ever runs. That was worth checking and it is
  not a gap.
- **A seed that places more monuments at size 1000.** See §7.

## 6. Making this self-checking: two new scripts

Both are pure analysis, live under `scripts/`, and touch no stage port.

### `scripts/capture/coverage.py` — what a capture is worth, before it is scored

```
py -3 scripts/capture/coverage.py traces/1000-12345-all2 traces/4500-1337-connect
```

Reads `registry.rs::all()` for the registered `(class, description)` set — from the source, so a
lane that registers a stage cannot forget to update a script argument — and reports, per capture:
how many boundaries were snapshotted, how many registered instances have something to score, which
registered instances sit on a **NOMOVE boundary** (a PASS there proves only the copy), and which
*unregistered* instances move a layer (the porting queue). Exit code is the number of vacuous
registered instances.

Measured today against the two whole-pipeline traces:

| trace | boundaries | registered + scoreable | registered + VACUOUS | unported but scoreable |
|---|--:|--:|--:|--:|
| `1000-12345-all2` | 92 | 23 | **26** | 14 |
| `4500-1337-connect` | 93 | 45 | **5** | 37 |
| `mountain-1337-5000` | 1 | 1 | 0 | 0 |

The 49 registered rows at 1000 match docs/status/COVERAGE.md's `A registered = 49` exactly, and the five vacuous
rows at 4500 are precisely the five docs/status/COVERAGE.md calls out (Mountains, `GeneratePowerlineTopology`,
`PlaceMonumentsOffshore`, `GenerateTerrainMesh`, `GenerateTextures`). The scoreable counts run one
or two below `verify.ps1`'s pass counts because this script only looks at boundary layer movement;
`verify.ps1` additionally scores spawn dumps and run-level path files that live outside the
boundary. Treat it as a preflight, not as a replacement for the sweep.

`scripts/capture/layers.py` was refactored into `moved_layers(trace)` plus a `main()` so this script could
import it rather than copy the `same-as.txt` resolution. Its CLI is unchanged.

### `scripts/capture/biomecensus.py` — would this world give the stage anything to do

```
py -3 scripts/capture/biomecensus.py <layer-dir> [stages.jsonl-or-trace]
py -3 scripts/capture/biomecensus.py --brief <layer-dir>...
```

`<layer-dir>` is either a `worldgen-lab layers --out DIR` directory or any snapshot directory inside a
trace, so a **candidate** seed and a **captured** one are read the same way. Reports biome
composition (whole-map and restricted to `Mainland`), which topology bits the base layers set, and —
given a stage list — how many cells each `Place*` instance's `SpawnFilter` admits, reproducing
`SpawnFilter.GetFactor > 0.5` including the splat-coverage branch. This is what produced §3.

## 7. What I could not determine

Stated rather than filled in.

- **Why `Main Monuments` @43 and `Tunnel Entrances` @45 place nothing at size 1000.** It is not the
  filter: 28 555 cells pass at seed 12345 and 42 492 at seed 1000. It is not the per-prefab
  `MonumentInfo.MinWorldSize` either — `rules-12345-1000/monuments.json` shows **only two** prefabs
  in the whole set above 0 (one `monument/xlarge` and one `monument/large`, both 3500). What is
  measured is that `snapshots/043-PlaceMonuments/landmarks.json`,
  `045-.../landmarks.json` and `081-.../landmarks.json` are all **the same 2885 bytes** at size 1000
  against 80 709 / 99 965 / 156 985 at 4500 — nothing is placed from order 43 onward. The rejection
  is somewhere in `TryFindSpawn` (`MinDistanceSameType` 500 on a 1000 m map, the placement map, or
  the relaxation tiers), and I did not isolate which. **So I cannot say whether some other size-1000
  seed would place a main monument**, and the matrix does not claim one would.
- **Whether `PlacePowerlineObjects` @93/@97 could be made non-vacuous at size 1000.** Both spawn 0
  objects at seed 12345 and 23/62 at 4500. `GeneratePowerlineLayout` does produce a path at 1000
  (1 path, 25 nodes), so the block is downstream, and I did not chase it. Not counted as gain for
  capture #5.
- **Total server wall time per capture.** The `*-server.log` files carry no timestamps, so §4
  reports the worldgen sum from `stages.jsonl` and says so. The 4500 figure (273 s of generation)
  is a lower bound on a run's cost, not the run.
- **Whether the `dungeonComponents` walk actually emits what `GenerateDungeonGrid` needs.** The
  probe compiles against build 287 (CAPTURE-GAPS §7a) but has never run, so capture #1's payoff is
  the plan's, not a measurement's.
