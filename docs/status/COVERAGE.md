# What is proven bit-exact

**Current status on build 25675327 (protocol 289) is in the [README](../../README.md#status):** nine
whole maps identical to the game's, and `task verify:all` with no failing stage. This file is the
per-stage accounting, and **every tally below predates the retarget**: the sweep traces
(`1000-12345-all2`, `4500-1337-connect`) are build 287; some rows are 25129933 or 286 and say so.
The method and the four claims still apply; re-run [Re-measuring](#re-measuring) before quoting a
per-stage number for 289.

This is not [CAPTURE-GAPS.md](CAPTURE-GAPS.md). That file answers *what must the next capture
carry*; this one answers *what does the corpus already prove*.

## The four claims, kept apart

"Tested bit-exact" is four claims and conflating them is the whole risk:

- **A — registered.** An entry in `worldgen/src/stages/registry.rs::all()`, keyed by class (+
  `Description` where instances differ). Unregistered stages print `not ported` and `verify.ps1`
  drops the row: silently absent, not failing.
- **B — scored.** A row in `verify.ps1`'s output against a captured boundary. **SKIP is not a pass**
  — the exit code excludes skips on purpose, because "inputs absent" differs from "wrong".
- **C — exact.** PASS, at which size, against which trace, on which build.
- **D — meaningful.** Where the `-in` and `-out` snapshots are byte-identical on every claimed layer,
  "wrote nothing" and "correct" are the same row. **A stage passing only in that regime is not
  proven.**

D is measured by diffing each boundary's snapshot pair per layer (`scripts/capture/layers.py`,
resolving `same-as.txt`) and intersecting the moved set with what the port claimed.

## Headline

Denominator: the game's own stage list — `stages.jsonl` records with non-null `seedIn`, excluding the
169 nested `AddToHeightMap`/`AddToAlphaMap` records `ProcessProceduralObjects` runs per prefab.

`scripts/capture/coverage.py <trace>` is the tool of record for D: it intersects "has a registry entry"
with "the snapshot pair differs", and asserts the four rows partition the boundaries. Newest, 2026-09-08
on `main` 69a06e4, **build 287**:

| `coverage.py` | @1000 (`1000-12345-all2`) | @4500 (`4500-1337-connect`) |
|---|--:|--:|
| snapshotted boundaries | 92 | 93 |
| registered **and scoreable** — moves a layer | 37 | 82 |
| registered but **VACUOUS** — in == out | 50 | 6 |
| **unported** but scoreable — the queue | 0 | 0 |
| **unported** and unscoreable — no layer moves | 5 | 5 |

**The porting queue was empty at both sizes.** The five unported boundaries are the mesh stages —
`GenerateRiverMeshes` @31, `GenerateRailMeshes` @167, `GenerateRoadMeshes` @169, `GenerateWireMeshes`
@171, `CollateTrainTracks` @7222. Their boundaries are `NOMOVE` because the meshes are an
intermediate: `AddToWaterMap`/`AddToHeightMap` components on them are deferred to
`ProcessProceduralObjects` @173, which is their oracle (§10).

The high vacuous count at 1000 is the world, not coverage: a 1000 map has no icebergs, shore ice,
river rocks or rivers to place. 4500 is where those stages are proven; 1000 shows only that they do
not write when the game does not.

## Evidence

Newest tallies, **all build 287 (the port's target at the time)**:

```
task verify:all                                    # 2026-09-11: 239P 1F, nine rows, 158 skip, 10 STALE, 25 degraded
pwsh scripts/verify/verify.ps1 -Trace <abs>/traces/1000-12345-all2  -Seed 12345 -Size 1000   # 39P 0F, 2 degraded
pwsh scripts/verify/verify.ps1 -Trace <abs>/traces/4500-1337-connect -Seed 1337  -Size 4500  # 84P 1F, 2 degraded
cargo test --release                                                                  # 427 passed
worldgen chain --trace traces/4500-1337-connect --size 4500
  # 81 chained and scored, 4 identity boundaries, 1 unscored, 5 patched from the capture, 2 failed — zero drift
```

- **The single F** is `PlaceMonuments` @43 on `4500-1337-connect`: 1 height byte of 33,570,818, max
  delta 1, other layers EXACT. It is the build-25129933 placement bake scored against a build-287
  trace — one bundle texture moved across the update. Against the build-287 bake it is EXACT. Not a
  port defect; under `chain` it surfaces as `first drift at order 43` plus 65 DRIFT/STALE rows.
- **Chain:** the 5 patches are the five mesh stages; the 2 failures are `ProcessProceduralObjects`
  @1/@173 refusing on the absent `procobj-alpha.bin` — one capture gap, counted twice. The tally
  includes two harness rows (`base layers`, `GenerateErosion`).
- **STALE is not "green":** four of the 10 STALE rows (`1000-12345-alpha`, build 288) are real
  instance-level diffs in `PlaceCliffsUniform`/`PlaceDecor*` — prefab data moving between builds.
  So **239P 1F is a build-287 claim**.
- `4500-1337-b25`'s order-43 STALE needs `MAPX_RULES_TRACE=traces/1000-12345-rules-b25`, which is
  absent from the corpus.
- **`.map` emit** was `BYTE-IDENTICAL` at 12345/1000 under `chain --truth`, while borrowing six
  `Monument` prefabs from the reference — see §3, Lighthouses.

## Re-measuring

On build 25675327 the corpus is `traces/25675327-1000-12345`, `25675327-4500-1337` and their
`-{procobj,erosion,rules,assetrules}` siblings plus `25675327-gjk-witness`; `verify.ps1`'s `$PortBuild` is 289.

```
py -3 scripts/capture/coverage.py <trace>          # the Headline table
py -3 scripts/capture/layers.py <trace>            # which boundary moves which layer
task verify:all                                    # per-stage sweep; rows in scripts/verify/verify-all.sh
task verify -- -Trace <abs trace> -Seed S -Size N  # one trace
task chain -- --trace <trace> --size N             # replay on the port's own state; catches carried errors
```

- **Quote every tally with its build.** Read the printed tally, not the exit code.
- **Not from a worktree.** `verify.ps1` resolves `traces/` relative to the cargo root and does not
  read `MAPX_TRACES`; run rows by hand with absolute `-Trace` paths, or from the main tree.
- **Placement bake required.** Every `TerrainPlacement` consumer (eleven `PlaceMonuments` orders,
  `PlaceRoadObjects`, `PlacePowerlineObjects`, `GenerateDungeonGrid`) exits on `no bake`. The bake is
  keyed on `monuments.bundle`, so a game update invalidates it; recipe in
  docs/guides/PLACEMENT-BAKE.md §"Running it". One matching texture hash is not bake equivalence.
- **Pin rules by build.** A world capture runs `MAPX_MONUMENT_RULES=0`; without `MAPX_RULES_TRACE`
  the rules come from whichever sibling sorts first — possibly another build. `task probe:rules`
  captures them; a `degraded::note` names the source either way.

## Per-instance table

One row per `class` + `Description`; `@N` is the order at that size, and a row with two orders is two
instances. `moved` is the layer diff across the boundary; `claims` is what the port returned. Build
287 sweep traces unless a row says otherwise.

Verdict: **PROVEN** = exact where the claimed layers actually change · **trivial** = exact only where
in == out · **FAIL** = a scored miss · **unported** = not in `all()` · **split** = one half exact, the
other not.

| class | instance | A | @1000 | @4500 | verdict |
|---|---|:-:|---|---|---|
| ProcessProceduralObjects | Procedural Objects | Y | @1 NOMOVE / @172 **alpha EXACT** on `1000-12345-alpha` | @1 NOMOVE / @173 ERROR — no `procobj-alpha.bin` in any 4500 capture | **split**: `AddToAlphaMap` exact; `AddToHeightMap` raycast **94.86%**, see §10 |
| GenerateHeight | Height Map | Y | PASS height / moved height | PASS height / moved height | **PROVEN** both |
| GenerateBiome | Biome Map | Y | PASS biome / moved biome | PASS biome / moved biome | **PROVEN** both |
| GenerateTopology | Topology Map | Y | PASS topology / moved topology | PASS topology / moved topology | **PROVEN** both |
| GenerateSplat | Splat Map | Y | PASS splat / moved splat | PASS splat / moved splat | **PROVEN** both |
| PlaceMonuments | Mountains | Y | PASS / **NOMOVE** | PASS / **NOMOVE** | **trivial both** at seed 1337; **EXACT on four layers at 5000**, see §1 |
| PlaceMonuments | Canyons | Y | NOMOVE | @13 PASS height topology splat | **PROVEN** @4500, see §1 |
| PlaceMonuments | Jungle Swamps | Y | PASS / NOMOVE | PASS / height topology splat | **PROVEN** @4500 |
| PlaceMonuments | Lakes | Y | PASS / NOMOVE | PASS / height topology splat | **PROVEN** @4500 |
| PlaceMonuments | Oasis | Y | NOMOVE | @19 PASS height topology splat | **PROVEN** @4500, see §1 |
| GenerateErosion | Terrain Erosion | Y | PASS height | PASS height | **PROVEN** both |
| GenerateRiverLayout | River Layout | Y | PASS, **claims nothing** | PASS River (4 paths, 994 nodes) | **PROVEN** @4500; vacuous @1000, see §2 |
| GenerateRiverTopology | River Topology | Y | PASS / NOMOVE | PASS topology | **PROVEN** @4500 |
| GenerateRiverTerrain | River Terrain | Y | PASS / NOMOVE | PASS height + River | **PROVEN** @4500 |
| GenerateRiverTexture | River Texture | Y | PASS / NOMOVE | PASS splat | **PROVEN** @4500 |
| GenerateRiverMeshes | River Meshes | n | NOMOVE | NOMOVE | unported; oracle is @173 |
| PlaceRiverObjects | River Objects | Y | PASS, **0 spawns**, NOMOVE | PASS topology + 663 spawns | **PROVEN** @4500 |
| PlaceMonuments | Harbors | Y | height topology splat | @35 PASS height topology splat alpha | **PROVEN** @4500; **selection exact**, see §3 |
| PlaceMonuments | Fishing Villages | Y | PASS topology | PASS topology | **PROVEN** both (terrain); selection see §3 |
| PlaceMonuments | Desert Military | Y | NOMOVE | @39 PASS height biome topology splat | **PROVEN** @4500, see §1 |
| PlaceMonuments | Arctic Bases | Y | NOMOVE | @41 PASS height topology splat | **PROVEN** @4500, see §1 |
| PlaceMonuments | Main Monuments | Y | NOMOVE | @43 height biome topology splat alpha | **PROVEN** @4500 against the build-287 bake; bit-exact on `4500-1337-b25` with 25129933 rules pinned. The sweep's one FAIL is the 25129933 bake, see Evidence |
| PlaceMonuments | Tunnel Entrances | Y | PASS / NOMOVE | PASS / height topology splat | **PROVEN** @4500 |
| GenerateRailRing | Rail Ring | Y | PASS placement / NOMOVE | PASS placement + Rail (1 path, 1288 nodes) | **PROVEN** @4500 |
| GenerateDungeonGrid | Tunnels | Y | @49 PASS height topology splat alpha placement | @49 PASS height topology splat alpha placement | **PROVEN both** — five layers, see §8 |
| GenerateRailLayout | Rail Layout | Y | PASS placement / NOMOVE | PASS placement + Rail (6, 1683) | **PROVEN** @4500 |
| GenerateRailBranching | Rail Branching | Y | PASS placement / NOMOVE | PASS placement + Rail (14, 2418) | **PROVEN** @4500 |
| GenerateRailSiding | Rail Siding | Y | PASS placement / NOMOVE | PASS placement + Rail (37, 3162) | **PROVEN** @4500 |
| GenerateRailTerrain | Rail Terrain | Y | PASS height / NOMOVE | PASS height + Rail | **PROVEN** @4500 |
| PlaceMonuments | Tiny Monuments | Y | NOMOVE | @59 PASS height topology splat | **PROVEN** @4500, see §1 |
| PlaceMonuments | Jungle Ruins | Y | NOMOVE | @61 PASS height topology splat alpha | **PROVEN** @4500, see §1 |
| PlaceMonuments | Swamps | Y | NOMOVE | @63 PASS height biome topology splat | **PROVEN** @4500, see §1 |
| PlaceMonuments | Ice Lakes | Y | NOMOVE | @65 PASS height topology splat | **PROVEN** @4500, see §1 |
| GenerateRoadRing | Road Ring | Y | PASS placement / NOMOVE | PASS placement + Road (1, 1476) | **PROVEN** @4500 |
| GenerateRoadLayout | Road Layout | Y | PASS placement + Road | PASS placement + Road (25, 3282) | **PROVEN** both |
| GenerateRoadLayout | Trail Layout | Y | PASS placement + Road | PASS placement + Road (88, 5638) | **PROVEN** both |
| PlaceMonumentsRoadside | Road Monuments | Y | @73 PASS / NOMOVE | @73 PASS / height biome topology splat alpha | **PROVEN** @4500 — five layers; `paths` moves here and is not claimed |
| GenerateRoadTopology | Road Topology | Y | PASS topology placement | PASS topology placement | **PROVEN** both |
| GenerateRailTopology | Rail Topology | Y | PASS / NOMOVE | PASS topology | **PROVEN** @4500 |
| GenerateRoadTerrain | Road Terrain | Y | PASS height + Road | PASS height + Road | **PROVEN** both |
| PlaceWaterTreatmentPipes | Procedural Component | Y | @81 PASS / **NOMOVE** | @81 + @82 PASS / height topology | **PROVEN** @4500 (2 instances) |
| GenerateRoadTexture | Road Texture | Y | PASS splat | PASS splat | **PROVEN** both |
| GenerateRailTexture | Rail Texture | Y | PASS / NOMOVE | PASS splat | **PROVEN** @4500 |
| PlaceRoadObjects | Road Substations | Y | PASS + 2 spawns | PASS + 19 spawns | **PROVEN** both |
| GeneratePowerlineLayout | Power Line Layout | Y | PASS Powerline (1, 25) | PASS Powerline (20, 1355) | **PROVEN** both |
| GeneratePowerlineTopology | Power Line Topology | Y | PASS / NOMOVE | PASS / NOMOVE | **trivial both** — `Process` is empty; registered as a tripwire |
| PlacePowerlineObjects | Power Line Substations | Y | PASS, **0 spawns**, NOMOVE | PASS + 23 spawns | **PROVEN** @4500 |
| PlaceRoadObjects | Telephone Poles | Y | PASS topology + 19 spawns | PASS topology splat + 808 spawns | **PROVEN** both |
| PlacePowerlineObjects | Transmission Towers | Y | PASS, **0 spawns**, NOMOVE | PASS topology splat + 62 spawns | **PROVEN** @4500 |
| PlaceMonuments | Caves | Y | NOMOVE | @99 PASS height topology splat alpha | **PROVEN** @4500, see §1 |
| PlaceMonuments | Underwater Labs | Y | PASS topology | PASS topology | **PROVEN** both (terrain only) |
| GenerateDungeonBase | Underwater Labs | Y | @103 PASS topology, 54/54 segments | @104 PASS topology, 58/58 segments | **PROVEN** both, see §9 |
| GenerateOceanTopology | Ocean Topology | Y | @105 @345 PASS topology | @106 @7214 PASS topology | **PROVEN** both (2 instances) |
| GenerateCliffTopology | Cliff Topology | Y | @107 @347 PASS topology | @108 @7216 PASS topology | **PROVEN** both (2 instances) |
| PlaceCliffs | Coastal Cliffs | Y | @109 PASS height topology splat placement | @110 PASS height topology splat placement | **PROVEN** both, see §6 |
| PlaceCliffs | Coastal Cliffs Small | Y | @111 NOMOVE | @112 PASS height topology splat placement | **PROVEN** @4500, see §6 |
| PlaceCliffsUniform | Cliffs Hills | Y | splat placement | @114 PASS / splat placement | **PROVEN** @4500 |
| PlaceCliffsUniform | Cliffs Hills Small | Y | topology placement | @116 PASS / topology placement | **PROVEN** @4500 |
| PlaceDecorUniform | Cliffs Jutting | Y | @117 NOMOVE | @118 PASS / height topology splat placement | **PROVEN** @4500, see §6 |
| PlaceDecorUniform | Cliffs Jutting Arctic | Y | @119 PASS / height topology splat | @120 PASS / height topology splat placement | **PROVEN** both, see §6 |
| PlaceDecorUniform | Coastal Rocks Large Arctic | Y | height topology | @122 PASS / height topology | **PROVEN** @4500 |
| PlaceDecorUniform | Coastal Rocks Large | Y | height topology splat | @124 PASS / height topology splat | **PROVEN** @4500 |
| PlaceDecorUniform | Coastal Rocks | Y | height topology | @126 PASS / height topology | **PROVEN** @4500 |
| PlaceDecorWhiteNoise | Rock Formations | Y | NOMOVE | @128 PASS / height topology placement | **PROVEN** @4500 |
| PlaceDecorWhiteNoise | Rock Formations Arctic | Y | NOMOVE | @130 PASS / height topology placement | **PROVEN** @4500 |
| PlaceDecorWhiteNoise | Medium Rock Formations | Y | topology | @132 PASS / topology | **PROVEN** @4500 |
| PlaceDecorValueNoise | Arid Rock Formations | Y | NOMOVE | @134 PASS / topology splat | **PROVEN** @4500 |
| PlaceDecorUniform | Shore Ice | Y | NOMOVE | @136 PASS / topology splat | **PROVEN** @4500 |
| PlaceDecorValueNoise | Small Rock Formations Arctic | Y | NOMOVE | @138 PASS / topology | **PROVEN** @4500 |
| PlaceDecorValueNoise | Small Rock Formations Arid | Y | topology | @140 PASS / topology | **PROVEN** @4500 |
| PlaceDecorValueNoise | Small Rock Formations Jungle | Y | NOMOVE | @142 PASS / topology | **PROVEN** @4500 |
| PlaceDecorUniform | River Rocks | Y | NOMOVE | @144 PASS / topology | **PROVEN** @4500 |
| GenerateErosionSplat | Terrain Erosion splatting | Y | PASS splat | PASS splat | **PROVEN** both |
| PlaceMonumentsOffshore | Offshore Monuments | Y | PASS 2 spawns / NOMOVE | PASS 2 spawns / NOMOVE | **PROVEN** by spawn dump only — and there is nothing else to prove, see §7 |
| PlaceMonuments | Lighthouses | Y | PASS topology | PASS topology | terrain **PROVEN** both; **spawn search diverges @1000**, see §3 |
| PlaceDecorWhiteNoise | Icebergs | Y | NOMOVE | @152 PASS / topology splat | **PROVEN** @4500 |
| PlaceDecorUniform | Icesheets | Y | topology splat | @154 PASS / topology splat | **PROVEN** @4500 |
| PlaceRoadObjects | Road Objects | Y | PASS + 10 spawns | PASS + 430 spawns | **PROVEN** both |
| PlaceDecorUniform | Roadside Wrecks | Y | @157 @159 NOMOVE | @158 @160 PASS / topology | **PROVEN** @4500 (2 instances) |
| GenerateTerrainMesh | Terrain Mesh | Y | @161 SKIP / **NOMOVE** | @162 SKIP / **NOMOVE** | **trivial both** — `Process` writes no terrain state; `world_map` vs `layers/terrain.bin` is the real test |
| PlaceJungleVines | Place Vine Trees | Y | @163 @164 PASS / **NOMOVE** | @164 @165 PASS topology | **PROVEN** @4500 (2 instances) |
| GenerateRailMeshes | Rail Meshes | n | NOMOVE | NOMOVE | unported; oracle is @173 |
| GenerateRoadMeshes | Road Meshes | n | NOMOVE | NOMOVE | unported; oracle is @173 |
| GenerateWireMeshes | Wire Meshes | n | NOMOVE | NOMOVE | unported, no oracle (mesh) |
| GenerateClutterTopology | Clutter Topology | Y | PASS topology | PASS topology | **PROVEN** both |
| GenerateTextures | Terrain Textures | Y | @351 SKIP / **NOMOVE** | @7220 SKIP / **NOMOVE** | **trivial both** — `world_maps` vs the six `layers/*.bin` is the real test |
| CollateTrainTracks | Train Track Collation | n | NOMOVE | NOMOVE | unported, no oracle (mesh) |

## What is NOT proven, and why

### 1. `PlaceMonuments` transforms — CLOSED; Mountains still vacuous at 1337

All twelve terrain instances are bit-exact on real layer movement, five layers including alpha at
4500. Mountains places nothing at seed 1337 at either size, so its rows are not evidence; where it
does place it is EXACT:

```
worldgen-lab stage --order 11 --trace traces/mountain-1337-5000-mat --size 5000
  height    EXACT   topology EXACT   biome EXACT   splat EXACT
```

That was 470 / 21 / 421 bytes off before the fix. The cause was an input: `landmarks.json` records
`Transform.rotation`/`lossyScale`, decompositions of the world matrix rather than what
`World.SpawnPrefab` passed. The port takes the transform from `placement-matrices.json`
(`stages/monument_terrain.rs`, `formats/placementmatrix.rs`; `unity/matrix/tests.rs` reproduces the
game's `localToWorld` bit for bit). Before/after per order: evidence file.

**Requires the trace to carry `placement-matrices.json`.** Without it the stage falls back to the
imprecise transform and names the monuments affected. There is no seed on disk where Mountains places
at 4500.

### 2. Claimed outputs with no truth

Size 1000 generates no rivers; `GenerateRiverLayout` returns `paths: [("River", [])]` and the `-out`
snapshot has no `paths.json`. `GenerateRailRing` @47 @1000 does the same for `Rail`. These once read
as PASS; the `UNSCORED`/`PARTIAL` markers (see Harness markers) now keep them out of the pass count.

### 3. Monument *selection* is a separate oracle

A green `PlaceMonuments` row proves terrain application **given the right monuments**, taken from
`landmarks.json`. Selection is `worldgen-lab replay` against `monument-draws-*.bin`, which no
whole-pipeline trace carries, so `verify.ps1` SKIPs it.

Build 286 (`traces/287-ue-1337-4500`'s `monument-scores-*.bin` are 0 bytes, so it re-verifies draws
only):

| order | instance | draws | scores (gates) | trace |
|--:|---|---|---|---|
| 11 | Mountains | 585/585 | *none captured* | `mountain-1337-5000` (build ?) |
| 13 | Canyons | 555/555 | 57/57 | `4500-1337-ue` |
| 15 | Jungle Swamps | 16248/16248 | 118/118 | `4500-1337-ue` |
| 17 | Lakes | 20448/20448 | 993/993 | `4500-1337-ue` |
| 19 | Oasis | 15867/15867 | 628/628 | `4500-1337-ue` |
| 35 | Harbors | 288969/288969 | 78932/78932 | `4500-1337-gates2` |
| 37 | Fishing Villages | 156822/156822 | 1830 / 23962 → **18,639 / 18,639** on `4500-1337-full2` after the boat-path gate (2026-09-04) | `4500-1337-gates2` |
| 39 | Desert Military | 600/600 | 38/38 | `4500-1337-gates` |
| 41 | Arctic Bases | 8340/8340 | 220/220 | `4500-1337-gates` |
| 45 | Tunnel Entrances | 1993803/1993803 | 47994/47994 | `4500-1337-gates2` |

Build 25129933, all EXACT (2026-09-08):

| order | instance | draws | scores | trace |
|--:|---|--:|--:|---|
| 43 | Main Monuments | 6,662,649 | 270,288 | `4500-1337-b25-final` |
| 59 | Tiny Monuments | 5,731,329 | 35,921 | `4500-1337-b25-gates3` |
| 61 | Jungle Ruins | 3,622,197 | 2,710 | `4500-1337-b25-gates3` |
| 63 | Swamps | 990,768 | 12,031 | `4500-1337-b25-gates3` |
| 65 | Ice Lakes | 2,806,812 | 32,080 | `4500-1337-b25-gates2` |
| 99 | Caves | 2,128,578 | 111,692 | `4500-1337-b25-env` |
| 101 | Underwater Labs | 159 | 10 | `4500-1337-b25-final` |
| 149 | Lighthouses | 8,634 | 671 | `4500-1337-b25-lh` |

- Caves needs `-EnvVolumes` (`CheckEnvironmentVolumes` is the gate it exists for). It is opt-in:
  `env_volume_checks.json` reached 181 MB at 4500 and exhausted memory. Other orders over-accept at
  that gate (573 candidates on 43, 16 on 149) and still score 100%.
- **Anchor positions were not checked** in any replay above — none carries `prefabs.json`.
- **Open: Lighthouses @149 at 12345/1000.** The terrain is exact, but the port spawns id `610633799`
  at two positions where the game has one, and neither is the game's — the *search* diverges and the
  extra spawn follows. Don't chase the count. @149 has never been scored for selection at 1000; next
  step is a draw-stream capture scoped to order 149 at 12345/1000 and a replay to the first divergent
  candidate. Ruled-out list: evidence file; also `research/memory-notes/lighthouses-wrong-at-1000.md`.
  The prefab harness is strictly more sensitive than the layer diff here.

### 4. Rows that SKIP at both sizes, and empty fixtures

`GetNormal`, `GetHeight`, `river walk`, `PlaceMonuments` (replay) and `OBB.SqrDistance` SKIP against
both sweep traces — none carries `normals.bin`, `heights.bin`, `monument-draws-*.bin`, `gjk-out.bin`.
Where they are covered:

| check | fixture | result | build |
|---|---|---|--:|
| GetNormal | `traces/4500-1337` | 1023994 / 1023994 | 286 |
| GetHeight | `traces/4500-1337` | 1106944 / 1106944 | 286 |
| river walk | `traces/4500-1337` | 0 / 10009 diverge | 286 |
| OBB.SqrDistance | `traces/gjk-witness` | 7 × 20000, all 100% | n/a (designed pairs) |

`traces/4500-1337` is a different game (CAPTURE-GAPS §4: five rivers vs four, river separation
260 m → 520 m), so the samplers are green only on a build the port does not target.

**An empty fixture is not a fixture.** `traces/1000-12345-linuxgate`'s `heights.bin`/`normals.bin` are
0 bytes and the tools report `0 / 0 (NaN%)`, exit 0. `verify.ps1` now treats empty as missing; any new
reader must assert a nonzero count.

### 5. Known-incomplete items

- **`dungeonComponents`: closed.** `rules-1337-4500-assets2/assetrules.json` has 384 records, 0 with
  `dungeonComponents` (the sweep landed after that capture); `dungeonrules.json` is the capture that
  answers it, and both dungeon stages are PROVEN (§8, §9).
- **The `.map` writer's 4500 layer-substitution test is unproven** — CAPTURE-GAPS §5; every build-287
  4500 map on disk is truncated. Pick `.map` references by size: most on disk are truncated mid-save.
- **Build skew.** Everything covered *only* by a build-286 trace is called out in §3 and §4.

### 6. Decor and cliff placers — all 22 PROVEN @4500

| class | instances | @4500 |
|---|--:|---|
| `PlaceDecorUniform` (base class) | 10 | 10 PASS |
| `PlaceDecorWhiteNoise` | 4 | 4 PASS |
| `PlaceDecorValueNoise` | 4 | 4 PASS |
| `PlaceCliffsUniform` | 2 | 2 PASS |
| `PlaceCliffs` | 2 | 2 PASS |

- `PlaceCliffs` @110 @112 and `PlaceDecorUniform` @118 @120 load the only folders whose prefabs carry
  an `EnvironmentVolumeCheck`; they need `env_volumes.json` (`traces/4500-1337-negzero-partial`) and
  report `UNTESTABLE` without it rather than guessing the gate passes.
- `TerrainPlacementBlocked` is ported (`Kind::PlacementBlocked`, `Maps::placement`); every
  rock-formation prefab carries one.
- The `Quaternion.Euler(rotation.eulerAngles)` round trip sits in the caller, as in `World.AddPrefab`
  — see `placer::spawn_prefab`.
- `PlaceCliffs` scale is a descending trial ladder, not a draw. `place_cliffs.rs` walks it and refuses
  loudly on `PlaceCliffParameters`, which overrides both ends per prefab and is **not ported**.

### 7. Modifier-only monuments — closed

The probe postfixes both `ApplyTerrainPlacements` and `ApplyTerrainModifiers` and tags each record
`source`; `formats/placementmatrix.rs` reads both. A monument carrying both kinds emits two records
with byte-identical `pos`/`rot`/`scale` — they must collapse, or the second monument of a prefab gets
the first one's position. `PlaceMonumentsOffshore` @147 applies no terrain at all; its verdict is
complete, not thin.

### 8. `GenerateDungeonGrid` — bit-exact at both sizes

| | @1000 `1000-12345-all2` | @4500 `4500-1337-connect` |
|---|---|---|
| height / topology / splat / alpha / placement | **EXACT** | **EXACT** |
| Dungeon prefabs | 20 / 20 | **407 / 407** |

`World.SpawnPrefab` makes two terrain calls, `ApplyTerrainPlacements` then `ApplyTerrainModifiers`;
the stage had applied only the second. Only two `tunnel-upwards` placements spawn, at 4500 and not
1000, so **the size-1000 EXACT is not evidence for the placement path**. Triage by MISSING / WRONG /
SPURIOUS (`worldgen-lab stage --out DIR`) is what found it.

### 9. `GenerateDungeonBase` — bit-exact at both sizes

| | @1000 `1000-12345-all2` | @4500 `4500-1337-connect` |
|---|---|---|
| segments | **54 / 54** | **58 / 58** |
| topology | EXACT | EXACT |

A `linkId` is a Unity instance id, minted per process. `dungeon_base::link_rules_path` takes
`dungeonrules.json` from beside the `dungeon.json` being scored, and skips the link half with a
degraded note when it cannot. Residual: `1000-12345-alpha` (the only trace with both dumps from one
run) scores 52/54 — two rotation components where the port has `-0` and that probe predates
`NegativeZeroConverter`. `Summary` reports `only_zero_signs`; it still counts as a miss.

### 10. `ProcessProceduralObjects` height half — 94.86%, one stored byte at 4500

The `AddToHeightMap` half raycasts each mesh collider per cell (`unity/procobj/raycast.rs`). Scored on
`1000-12345-procobj-a` (build 25129933): **31052 / 32733 (94.8645%)** exact on `hitInfo.point.y`,
98.11% at 4500; triangle selection 0.00% wrong.

Settled, each with a control that fired (evidence file):

- The arithmetic is PhysX 4.1's own `raycast_triangleMesh` + RTree midphase, located in the shipped
  binary; `worldgen/physx/shim.cpp` compiles the source over FFI (`--features physx`) and matches the
  transcription in every bucket. No FMA/VEX, not `/fp:fast`.
- PhysX gets `Transform.position` / `.rotation` / `.lossyScale` (not the matrix-derived values, not
  the exact `localScale` product), with the quaternion **renormalised** (`PxTransform::getNormalized`).
  Every pose consumer goes through `pose_rotation`.
- `PxMeshScale` rotation is identity (best of three); cooking is the identity on vertex positions
  (`worldgen/physx/cook.cpp`); cast origins and vertex order are cleared.

What reaches the map (`downstream` in `cli/procobj.rs`, scoring the stored `Float2Short` value):
**0 differing shorts at 1000, 1 at 4500**. The residual is 1-2 ulp in the hit-point reconstruction
and has no named cause. Options: a capture that records `PxTransform`/`PxMeshScale` as PhysX holds
them (Unity exposes no API for either), or accept ~1 byte per 16k cells. Still at 0%:
`AddToWaterMap` and the `BoxCollider` path.

## Harness markers

`cli/stage.rs` emits these and `verify.ps1` maps each to a SKIP row (a shared `Untested-Reason` used by
both the stage table and the per-boundary loop), so a claim that scored nothing cannot read as a pass:

- **`UNSCORED`** — the capture holds no truth for any claim.
- **`VACUOUS`** — every scored claim is byte-identical between `-in` and `-out`.
- **`PARTIAL`** — some claims scored, some had no truth. Stays a PASS, says what it missed.
- **`UNTESTABLE`** — the *trace* lacks an input the stage needs. **Not** for a gate the port has not
  transcribed — that must still fail. `placer::require_scene` is its only caller;
  `stagekit::UNTESTABLE` documents the rule.

`verify.ps1` treats an empty fixture as missing and skips zero-byte `monument-draws-*.bin`.
