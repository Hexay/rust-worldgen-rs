# What the next capture has to carry

> **History (build 287, moved from `docs/status/` 2026-12-08).** §1 and §7 are closed despite their "blocks" headings; the corpus they describe is deleted. Current target: [TARGET-BUILD](../status/TARGET-BUILD.md).

This file registers what is **missing from the corpus**. For what the corpus already *proves* —
per stage instance, and which green rows are vacuous — see [COVERAGE-287.md](COVERAGE-287.md).

Measured 2026-09-01 against `traces/4500-1337-all2` and `traces/1000-12345-all2` with
`py -3 scripts/capture/layers.py <trace> <registered-classes>`. Every claim here is from that run or from
`ilspycmd`, not from the doc set.

The port is not currently blocked on porting effort. It is blocked in three places on data no
capture holds, and one of those blocks roughly sixty stages at once.

## 1. Prefab rule data — blocks every remaining terrain-writing stage

`monuments.json` has the keys and they are empty:

| trace | prefabs | terrainModifiers | terrainChecks | terrainFilters | terrainPlacements | terrainAnchors |
|---|--:|--:|--:|--:|--:|--:|
| `4500-1337-all2` | 93 | 0 | 0 | 0 | 0 | 0 |
| `1000-12345-all2` | 89 | 0 | 0 | 0 | 0 | 0 |
| `4500-1337-ue` | 15 | 0 | 0 | 0 | 10 | 2785 |
| `4500-1337-mon` | 15 | 0 | 0 | 0 | 1 | 22 |

The `-all2` captures ran with `MAPX_MONUMENT_RULES=0`, which is what took `monuments.json` from
1 GB to 1.4 MB — a deliberate trade that is now the binding constraint. The `-ue` capture has rules
but only for the 15 `unique_environment` prefabs, and even there `terrainModifiers` is empty.

Every stage below writes terrain *through* that rule data. Without it a port is guesswork, and the
sweep would score the guess rather than the algorithm:

```
34044  PlaceCliffsUniform    Cliffs Hills          splat placement
27549  PlaceCliffsUniform    Cliffs Hills Small    topology placement
19377  PlaceCliffs           Coastal Cliffs        height topology splat placement
16925  PlaceDecorUniform     Coastal Rocks         height topology
13750  PlaceMonuments        Main Monuments        height biome topology splat alpha
 5571  GenerateDungeonBase   Underwater Labs       topology
 3103  ProcessProceduralObjects                    height topology water alpha
 2895  GenerateDungeonGrid   Tunnels               height topology splat alpha
        ...and ~50 more PlaceMonuments / PlaceDecor* / Place*Objects instances
```

`traces/rules-12345-1000/monuments.json` (1.04 GiB, 89 prefabs) now carries them — but only for the
folders `PlaceMonuments`/`PlaceMonumentsRoadside`/`PlaceMonumentsOffshore` load. See §6 for the two
dungeon stages it does not reach, and **§6b for why the texture guids inside a `terrainPlacement`
record are not a second gap** — they resolve offline through the game's own shipped manifest, so
these stages are blocked on the scalar records here and on nothing else.

**What to capture:** the four empty arrays, for every prefab, at least once. They are static prefab
data — not per-run state — so one capture answers for every trace, exactly as `pathConnects`
already does (`stagekit/monument/connects.rs` reads any `monuments.json` in the trace collection). A rules
capture can therefore be its own short run at size 1000; it does not need to be paired with a
world. That also sidesteps the 1 GB problem: dump rules once, keep `MAPX_MONUMENT_RULES=0` on
every capture that is about a world.

## 2. `TerrainPathConnect.transform.position` — CLOSED

`GenerateRailLayout` @4500 and `GenerateRoadLayout` @4500 order 71 were each short by connector
world positions and nothing else:

| stage | was short by | residual |
|---|---|---|
| `GenerateRailLayout` order 51 | 4 of 1683 nodes, all `point 0` | 6.8e-5 m |
| `GenerateRoadLayout` order 71 | 1 of 3282 nodes, `Road 59 point 8` | 6.1e-5 m |

Both are `train_tunnel_double_entrance_b_72m` / `sphere_tank` — monuments whose connector sits
under a parent chain. Unity's native `Transform.position` walks that chain with *local* transforms
while the prefab dump records only the accumulated world triple, and the two disagree in the last
two to four bits. Six spellings were scored (`$rootPosition` and `$localPosition`, each raw, with
`lossyScale` folded into the vector, and with it folded into the matrix columns); none reproduces
the dumped value, and for rails `$rootPosition` was the worse of the two at 1.1e-4. No spelling was
ever going to work — the tunnel entrance's connector reads `z = 967.500061` and
`forward.x = 1.00000012`, values that only the native walk produces.

**Fixed by** `Snapshots.WriteLandmarks`, which now writes `$worldPosition`/`$worldForward` per
`TerrainPathConnect` on each *placed* monument — in `landmarks.json`, not on the prefab, where there
is no world to speak of. `stagekit/monument/connects.rs` prefers it and falls back to the composed spelling
when absent, so older captures still read. 141 connects over 46 monuments at 4500, so the cost is
noise. Both stages are bit-exact against `traces/4500-1337-connect`; captures older than that field
still miss those five nodes, because the information is not in them.

## 3. Nothing — eleven stages have no layer oracle and never will

These are byte-identical in and out at both sizes. That is not a weak capture, it is what the code
does:

```
3696  GenerateRailMeshes          3118  CollateTrainTracks       909  GenerateTerrainMesh
 371  PlaceMonumentsOffshore       238  ProcessProceduralObjects@1  136  GenerateRoadMeshes
  80  PlaceMonuments Mountains      43  GenerateWireMeshes        37  GenerateTextures
  22  GenerateRiverMeshes            1  GeneratePowerlineTopology
```

Two were on the open list as "ported, no oracle", which was the wrong reading of both:

- **`GeneratePowerlineTopology.Process` is empty.** Not unobservable — absent. It is registered
  anyway (`stages/powerline_topology.rs`) so that a wipe which fills the body in shows up as a
  sweep failure rather than as a hole nobody looks at.
- **`GenerateTextures` is the `.map` writer** — six `World.AddMap` calls and nothing else. It
  belongs to the serialiser work, not the stage port, and it cannot be scored by a layer diff
  because it does not touch a layer. Deliberately left unregistered. The serialiser it belongs to
  is `worldgen/src/mapfile/`, scored by `worldgen-lab mapfile` — see §5 for what that can and cannot
  be run against.

### 3a. The prefab harness exists now, and it does not reach nine of them

`StageOut` had no slot for prefabs, so a stage that spawns objects and moves no layer could not be
scored at all. It has one now — `spawndump` diffs a claim against `world.json`'s `spawnTimings`,
attributed by the folders the stage declares in its own fields. That retires the open question for
this section, in both directions.

**Nine of the eleven spawn no prefabs**, so the placement dump is not their oracle either:
`GenerateRoadMeshes`, `GenerateRailMeshes`, `GenerateRiverMeshes`, `GenerateWireMeshes`,
`GenerateTerrainMesh`, `CollateTrainTracks` and `GenerateTextures` contain **zero**
`World.AddPrefab`/`World.Spawn` call sites between them, and `GeneratePowerlineTopology.Process` is
empty. They build Unity meshes or write `.map` layers. What they need is a mesh oracle, which no
capture holds and which this harness is not.

**`PlaceMonumentsOffshore` is reachable and unported.** It spawns two oil rigs at both sizes —
`monument/offshore`, category `Monument`, recorded with position, rotation and scale — so the
harness can score it the day the stage exists. That moves it out of "no oracle" and into "not
ported", which is a different queue.

`PlaceMonuments Mountains` at the sizes where it places nothing has nothing to claim. **It is not
"already scored on its layers at 4500" — corrected 2026-09-02.** No seed on disk places a mountain at
4500: both `4500-1337-connect` and `4500-1337-all2` are byte-identical in and out at order 11, as is
1000. The only capture where it places is `traces/mountain-1337-5000`, and there it is short by 470
height, 21 biome and 421 splat bytes. See docs/status/COVERAGE.md §1.

### 3b. What the harness found on the stages that were already bit-exact

The object placers are scored on terrain today and were a free control: they spawn prefabs, so
their claims had to match before a single new row could be trusted. Three did, exactly —
`PlacePowerlineObjects` "Transmission Towers" (62 spawns), `PlaceRoadObjects` "Road Substations"
(19) and `PlacePowerlineObjects` "Power Line Substations" (23), 104 spawns with every id, position,
rotation and scale bit-identical. That is what says attribution by folder is sound; the counts match
per stage too.

The other three found defects **the eight-map diff cannot see**, on stages whose height, topology
and splat were all EXACT throughout:

| stage | when the harness landed | after reading `ToEuler` |
|---|---|---|
| `PlaceRiverObjects` | 8 of 663 rotations, not pure yaw | **663 spawns bit-exact** |
| `PlaceRoadObjects` "Road Objects" | 397 of 430 rotations, not pure yaw | rotations all exact; 8 of 430 positions remain |
| `PlaceRoadObjects` "Telephone Poles" | 9 of 808 rotations and 14 of 808 positions | **unchanged** — 9 rotations and 14 positions |

A 1-ulp rotation does not move a 2.2 m modifier disc, which is why the terrain rows stayed green
through all of it. The harness is strictly more sensitive than the layer diff, which is the point.

**Reading `QuaternionScripting::ToEuler` closed 405 of the 414 rotation differences.**
The yaw term had been *fitted* rather than read: `atan2(2wy, w² - y²)` won 42/42 on one stage's 42
samples and then scored only 799/808 on another's, with misses −42 to +16 ulp out. It turned out to
be exactly what the ZXY arm collapses to at `x = z = 0` — right about the algebra, and unable to
cover a non-yaw rotation at all. `SpawnClaim::refused_rotations` and `euler_angles_yaw` are both
gone; the extractor answers every rotation now. The 9 it does not fix are Telephone Poles', and
they are the transcendental rather than the algebra — see below. docs/spec/NATIVE-READING.md has the addresses, the two arms,
and a correction: the first reading of it used the *client* `UnityPlayer.dll`, which shares the
icall index and no addresses.

**The position residual is not `z`-only, and the claim that it was came from this harness.**
`differing_axes` used to report only the *first* differing axis, in the order x, y, z — so every
miss whose `x` happened to match was filed as "z". The 14 on Telephone Poles are really:

```
6 in z only      5 in x only      1 in x by -32 ulp      1 in x and y      1 in z by -2 ulp
```

Each is about one ulp *of its own magnitude*, not a fixed offset: `231.653198` against `231.653183`
is one ulp at 231, and the -32 ulp outlier is `0.08373117` against `0.08373141`, a 2.4e-7 absolute
difference that is only many ulps because the value is near zero. The one `y` miss is downstream —
`x` is an ulp out, so `GetHeight`'s bilinear weight shifts and the sampled height moves 16 ulps.

Two causes were proposed and both are rejected by measurement:

- **The slerp model.** `get_tangent` interpolates with `slerp::Model::default()`, but so does every
  other stage in the port, including the road stages that are bit-exact on their layers. Not a
  differentiator.
- **Segment boundaries.** If a 1-ulp `at` flipped `GetPoint`'s segment index, the misses would
  cluster where the fractional index is near an integer. They do not: median distance-to-integer is
  0.267 for the 14 misses against 0.245 for the 794 matches, and the closest match (0.0015) is
  nearer a boundary than the closest miss (0.0063).

What is left is that `GetPointCubicHermite` or `GetTangent` disagrees by an ulp on about 1.7% of
inputs. Both are shared with the road carve stages, where a 1-ulp path point cannot move a carved
cell — so this harness is the first thing able to see it, which is also why it has not been found
before. Not diagnosed further here.

It is **not** the transcendentals. Those explain the 9 remaining Telephone Poles *rotations* and
cannot produce an `x`-only position error: the position never passes through `asinf` or `atan2f`.

## 4. One capture is now a different game

`traces/4500-1337` and `traces/4500-1337-all2` are the same seed at the same size and are not the
same world. The older one has five rivers of 327/321/278/229/209 nodes; the newer has four of
346/321/188/139. The cause is a single constant — the minimum separation between rivers went from
260 m to 520 m — and the port tracked the newer build once that changed.

So `traces/4500-1337` is **stale, not passing**: `verify.ps1`'s river rows score it against a build
the port no longer targets. Keep it (it is not reproducible) but read a green row there as
"unchanged since 286", not as evidence.

The mesh stages build Unity meshes; the object placers spawn prefabs. Both are scoreable, but
against `prefabs.json` and the mesh dumps, not against the eight map layers the stage runner diffs.
That harness does not exist yet and is the honest prerequisite for calling them done.

## 5. Both `.map` files paired with the `-all2` captures are truncated

`WorldSerialization.Save` (v10) writes 1 MiB LZ4 chunks straight to the `FileStream`, each in one
`Write` call, so a process killed during the save leaves a file that ends *exactly* on a chunk
boundary and looks structurally valid until the protobuf runs out mid-field. 5 of the 39 `.map`
files on this machine are such files, including **every** build-287 map at size 4500 and the one
paired with `1000-12345-all2`. `scripts/verify/mapsweep.sh` is the check — `worldgen-lab mapfile --input
FILE.map` reports `short by N bytes` rather than a parse error; the other 34 round-trip byte-exact.

| file | payload | complete layers | short by |
|---|--:|---|--:|
| `mapx-1000-12345-20260901153041` (paired with `1000-12345-all2`) | 7 MiB | terrain, height, splat | 1,040,320 |
| `mapx-4500-1337-20260901153131` (paired with `4500-1337-all2`) | 48 MiB | terrain | 16,760,807 |
| `mapx-4500-1337-20260901133014` | 91 MiB | terrain, height | 28,278,738 |
| `mapx-4500-1337-20260901192352` | 90 MiB | terrain, height | 27,230,162 |
| `mapx-1000-12345-20260731100104` | 3 MiB | terrain | 1,044,455 |

**What this costs.** The layers that survive still match the paired capture byte for byte
(`terrain` at 4500, all three at 1000), so the pairing is sound as far as it goes — but there is no
complete build-287 map at size 4500, so the writer's "rebuild the container from captured layers"
oracle can only be run at size 1000. The 4500 claim is unproven, not failed.

**What to capture:** let the server finish `Save` before killing it. The map file is the last thing
written; the harness currently kills on the trace being complete, which is earlier.

**Why one file is enough per (seed, size, build).** Two runs of seed 12345 @1000 on build 287
(`…131357` and `…171806`) differ in exactly **4 bytes** — offsets 4..7, the low half of the
timestamp. Nothing else in a `.map` varies run to run, so a map from any run pairs with a capture
from any other run of the same seed, size and build.

## 6. Prefab rules for every prefab, not just the monument folders — CLOSED

`MonumentDump` patches the `Process` of `PlaceMonuments`, `PlaceMonumentsRoadside` and
`PlaceMonumentsOffshore` and loads each one's own `ResourceFolder`, so no folder outside the
monument tier had rules in any capture. That blocked the ten object placers and, from the other
side, nine dungeon folders. It was one gap, not two.

**Fixed by `probe/AssetRuleSweep.cs`**, which hooks the `Prefab` **constructor** instead of any
placer. Every `Prefab.Load` overload — generic or not, folder or id — bottoms out in
`new Prefab(name, object, manager, attribute)`, and `Prefab<T>` derives from `Prefab`, so one
non-generic target sees them all. That matters: patching a generic *instantiation* is what once
handed `GenerateDungeonGrid` an array of the wrong element type, which is why `MonumentDump` avoids
it. Folder listings come from `Prefab.FindPrefabNames`, which both Load families call.

`MAPX_ASSET_RULES` gates it and it is off by default: `*` for every prefab, or a comma-separated
list of substrings. Each id is dumped once. Output is `assetrules.json`, a separate file from
`monuments.json` so a capture can carry both.

**`traces/rules-1337-4500-assets2` is the capture to use**: 384 prefabs, 61 folder listings, 35 MB,
one 8-minute run at 4500, covering all eleven folders the object placers use. It supersedes
`-assets`, which is the same run without `pathSequences` and with `gameManager` still expanded
(86 MB). Rules are static prefab data, so it pairs with any world trace — `assetrules::locate`
finds it beside the trace, under the trace collection, or at `MAPX_ASSET_RULES`.

Two things learned while spending it:

- **Two back-references are the whole file size.** Each attribute record carries `prefabAttribute`
  and `gameManager`, and at `RuleDepth` 2 each expands to a dictionary of every prefab id in the
  game — once per attribute. That, not the rules, is why `monuments.json` is a gigabyte. Dropping
  both took the 4500 sweep from 86 MB to 35 MB with no loss.
- **`FieldWalker` at depth 2 answers for every rule type that matters.** `TerrainModifier`,
  `TerrainAnchor`, `DecorComponent`, `TerrainFilter`, `TerrainCheck`, `WaterCheck`,
  `EnvironmentVolumeCheck` and `PathSequence` are all flat scalars once the back-references are
  gone.

### What the object placers do with it

Eight of the ten instances are registered and bit-exact at both sizes: `PlaceRiverObjects`,
`PlaceRoadObjects` (Telephone Poles and Road Objects), `PlacePowerlineObjects` (Transmission
Towers), `PlaceJungleVines` and `PlaceWaterTreatmentPipes`. Every one of them writes terrain only
through `World.SpawnPrefab`'s two lines:

```csharp
prefab.ApplyTerrainPlacements(position, rotation, scale);
prefab.ApplyTerrainModifiers(position, rotation, scale);
```

Measured at 4500 before any of it was ported, every topology stamp those stages leave is a **disc**
whose bits are only ever set — `TerrainTopologyAdd`, radius from the modifier:

| stage | components | cells/stamp | bbox | implied radius | dumped `Radius` |
|---|--:|--:|---|--:|--:|
| 96 Telephone Poles (Building) | 808 | 1–4 | 2×2 | ~2.2 m | 2 |
| 33 River Objects (Decor) | 4 — one per river | 246–254 | 18×18 | ~20 m | 20 |
| 165 Vine Trees (Forestside) | 450 | 51–56 | 8×8 | ~9 m | 9 |
| 98 Transmission Towers (Building) | 62 | 63–83 | — | — | — |

### Three things the world captures still do not answer

1. **`Snapshots` does not write `hierarchy`.** `PlaceRoadObjects` skips every road whose `Hierarchy`
   is 2 or more — 63 of 88 at 4500 — and the per-boundary `paths.json` has no such field, so a port
   that defaults it to 0 puts telephone poles down every lane. The **run-level** `paths.json` does
   carry it (1 ring, 24 trunks, 63 lanes), and hierarchy is assigned once by the layout stage and
   never revised, so `pathdump::hierarchy_by_name` reads it from there. A snapshot writer that
   emitted the field would remove the cross-file dependency.
2. **`PathSequence` was not in the first sweep, and Transmission Towers needs it.**
   `PathSequencePowerline` swaps the prefab a draw selected, in `SpawnObjectsNeighborAligned` only.
   Without it order 98 missed 696 of 16.7M topology bytes at 4500 — about 2.4 of its 62 towers,
   which is what a prefab substitution looks like rather than a rotation error. All seven
   `decor/powerline` prefabs carry one: four `Rule: Powerline`, three `Rule: PowerlinePlatform`.
   With the array captured the stage is bit-exact. A capture without the key reads as
   `sequences_captured: false` rather than as "no sequence", so an old rules trace fails loudly.
3. **`TerrainPlacement`'s payload is texture pixels.** See below.

### 6a. TerrainPlacement textures — CLOSED, and the two substation instances are ported

`PlaceRoadObjects` "Road Substations" (@88/@87) and `PlacePowerlineObjects` "Power Line Substations"
(@94/@93) were refused by `assetrules::load_folder` rather than ported: their prefabs carry a
`TerrainPlacement`, and the dump records its eight `Texture2DRef`s as **GUIDs only**.

| prefab | Radius | Fade | size | maps it writes |
|---|--:|--:|---|---|
| `power substations/small/power_sub_small_{1,2}` | 20 | 10 | 60×600×60 | height, splat, topology |
| `power substations/big/power_sub_big_{1,2}` | 30 | 10 | 80×600×80 | height, splat, topology |

`AlphaMap` is false, `BiomeMask` is 0 and there is no `watermap`, so `Apply` reduces to exactly the
three layers those orders move — the whole of the miss is the placement, nothing else.

**This is not a capture gap** — §7b settled that, and the bake exists
([PLACEMENT-BAKE.md](../guides/PLACEMENT-BAKE.md), 518 entries, read by `worldgen/src/placementmaps.rs`). What
these two need is the pixels of `heightmap`, `splatmap0`, `splatmap1`, `topologymap` and `blendmap`
per placement (`alphamap` and `biomemap` are gated off here); `power_sub_small_1`'s are guids
`9d3b15be0637e7e4d9a108e813c79409`, `7989f9f31bc84a84ca9c03ee51742a4e`,
`c6fc07e5adae66749bfbcd86c58ee82a`, `b9e4d6337e2f8844a9f28e774aeac95b`,
`f04fb10d16aaa0049a6639d6ad31a9bf` — all in `monuments.bundle` alongside the ones the monument
stages already consume.

**CLOSED — the bake now covers them.** The diagnosis that the substation textures were in some other
bundle was wrong: they were in `monuments.bundle`'s 858 container entries the whole time, and the
producer simply never asked, because it was driven by the guids one rules capture referenced while
`cache_path` keyed the artefact on the bundle alone. A short bake and a complete one therefore
landed on the same path and could not be told apart. The bake is now a function of the bundle — see
docs/guides/PLACEMENT-BAKE.md — and re-measured with `worldgen-lab placements --coverage`:

| prefab | guids present in the bake |
|---|---|
| `mountain/mountain_1` | 5 of 5 |
| `power substations/small/power_sub_small_1` | **5 of 5** |
| all 716 terrain-slot textures in the manifest | **596 present, 0 absent, 120 not a slot** |

597 entries, 298 MB, 513,274,582 texels checksum-verified. The four spot checks from the first bake
reproduce byte-identically, so widening the scope added entries and changed none.

**Both substation instances are now wired and scored.** `assetrules::load_folder` reads
`terrainPlacements` into `LoadedPrefab`, and `pathobjects::spawn_chosen` runs
`terrainplacement::apply` before the modifiers — `World.SpawnPrefab`'s order. The bake is opened
once per stage for the union of `required_guids`, so the eight modifier-only instances still never
touch it.

**All four frames are bit-exact.** The last residual was not the monument lane's `TRS`/`inverse`
one at all — it was `World.AddPrefab`'s rotation round trip, which this port did not model:

```csharp
Serialization.AddPrefab(category, prefab.ID, position, rotation, scale);  // the ORIGINAL
if (!Cached) {
    rotation = Quaternion.Euler(rotation.eulerAngles);                    // re-derived
    SpawnPrefab(category, prefab, position, rotation, scale);
}
```

`monument_terrain` never had to care: it reads the post-round-trip rotation out of
`landmarks.json`. The spawn path computes its own, so it was handing `Matrix4x4.TRS` a
pre-round-trip quaternion.

| order / size | before the round trip | after |
|---|---|---|
| 87 @1000 Road Substations | bit-exact | bit-exact |
| 93 @1000 Power Line Substations | bit-exact | bit-exact |
| 88 @4500 Road Substations | 3 height + 6 splat bytes | **bit-exact** |
| 94 @4500 Power Line Substations | 7 height + 32 splat bytes | **bit-exact** |

Both control and treatment measured on the same tip, so the effect is this change alone and stays
separable from the `unity/matrix.rs` work landing beside it.

The round trip is **not** idempotent for these stages: every substation spawns on an arbitrary yaw
from `LookRotation` of a road tangent — 42 of them spread over the whole circle, none axis-aligned.
`Quat::euler_angles_yaw` transcribes it for pure yaw and refuses anything else; docs/spec/NATIVE-READING.md
records the icall address, why the general extractor was not transcribed, and the spelling table
that settled `atan2(2wy, w² - y²)` at 42/42 against the game's own recorded eulers.

`PlaceMonuments` "Mountains" still needs only the wiring — `monument_terrain::bake()` returns
`Textures::default()`.

Ask coverage with `worldgen-lab placements --coverage LIST`, which exists because of this: `--input`
alone prints a summary and one *sample* entry, not an index, so grepping its output for a guid
answers "absent" for every guid including the present ones. That is how the 0-of-5 above was
measured, and it was a plausible measurement of nothing.

## 7. Dungeon prefab component data — blocks `GenerateDungeonGrid` and `GenerateDungeonBase`

Both stages are pure prefab placers. `Process` never touches a layer; the only writes are
`World.AddPrefab` → `World.SpawnPrefab` → `prefab.ApplyTerrainPlacements` +
`prefab.ApplyTerrainModifiers`. So the layer rows

```
2895  GenerateDungeonGrid   Tunnels           order 49   height topology splat alpha
5571  GenerateDungeonBase   Underwater Labs   order 104  topology
```

(orders from `traces/4500-1337-connect/stages.jsonl`; at 1000 they are order 49 `height` and order
103 `topology`) are the rule data of the *dungeon cell* prefabs, applied at the positions the
placement algorithm chose. Neither is portable today, for two separate reasons.

### 7a. `rules-12345-1000` is monument-scoped by construction

> **Half of this is now closed by §6.** `AssetRuleSweep` hooks the `Prefab` constructor rather than
> a placer, so it sweeps whatever the run loads — including all nine dungeon folders.
> `traces/rules-1337-4500-assets2` holds `tunnel` (25), `tunnel-link` (22), `tunnel-station` (8),
> `tunnel-upwards` (48), `tunnel-transition` (4), `underwater-lab-base` (5), `-segment` (33),
> `-end` (3), `-transition` (1) — 145 prefab records with their `TerrainModifier`,
> `TerrainAnchor`, `TerrainFilter`, `TerrainCheck`, `WaterCheck`, `DecorComponent` and
> `EnvironmentVolume` data. What is still missing is the list below it: `DungeonGridCell`,
> `DungeonGridLink`, `DungeonBaseLink`, `DungeonBaseTransition` are **MonoBehaviour components**,
> not `PrefabAttribute`s, so `FindAll<T>` cannot reach them and the sweep does not carry them.
> A dungeon sweep therefore needs a component walk, not another folder list.
>
> **That walk is now written**: `AssetRuleSweep` emits a `dungeonComponents` block per prefab —
> `gridCells`, `gridLinks`, `baseLinks` (each with its `sockets` and `volumes`) and
> `baseTransitions`, with the socket and volume **local** transforms, which is all `GetBounds` and
> `position + rotation * socket.localPosition` need. It is gated on the nine folder names by
> `EndsWith` (a `Contains` on `/tunnel` would swallow `/tunnel-station`), so the
> `GetComponentsInChildren` costs nothing for the other tens of thousands of prefabs. The probe
> compiles clean against build 287's assemblies.
>
> **What is left is a capture, not code.** A `RustDedicated` was running throughout this work
> (PID 570040), and deploying a probe under a live server is how a capture gets corrupted, so no
> run was made. Re-capture with `MAPX_ASSET_RULES` covering the dungeon folders and this section
> closes.
>
> **Measured against the existing capture** (absolute path —
> `C:/Users/Hexay/rust-map-explorer/rust-seed-reversal/traces/rules-1337-4500-assets2`; a relative
> `traces/…` resolves inside your own worktree, which has cost three measurements today):
> `assetrules.json` holds 384 prefab records over 61 folders, 145 of them across the nine dungeon
> folders, and **`dungeonComponents` appears on none of them** — the walk has not been captured yet.
> What the terrain half already carries:
>
> | folder | prefabs | rules present |
> |---|--:|---|
> | `tunnel` | 25 | 89 terrainModifiers |
> | `tunnel-station` | 8 | 40 terrainModifiers |
> | `tunnel-upwards` | 48 | 48 terrainPlacements, 720 terrainModifiers, 7152 terrainFilters, 3312 terrainChecks |
> | `tunnel-link` | 22 | none |
> | `tunnel-transition` | 4 | none |
> | `underwater-lab-base` | 5 | none |
> | `underwater-lab-segment` | 29 | 2 terrainModifiers |
> | `underwater-lab-end` | 3 | 1 terrainModifier |
> | `underwater-lab-transition` | 1 | none |
>
> Two things follow. The §6 inference that the dungeon cells write terrain through
> `TerrainModifier`s rather than placements is **confirmed by measurement** — only `tunnel-upwards`
> carries a placement, and its 48 are covered by the bake. And `GenerateDungeonBase`'s topology-only
> 5571 bytes come from **three `TerrainModifier`s across 38 prefabs**, all captured; the stage is
> blocked on *where* those prefabs land, which is `DungeonBaseLink`'s sockets and volumes and
> nothing else.

**CAPTURED 2026-09-02 — `traces/rules-12345-1000-dungeon`.** The walk ran. `dungeonWalk: true`,
`capped: false`, 371 prefab records, and **`dungeonComponents` on 145 of them** — the same 145 across
the same nine folders that carried none before, in every folder rather than a subset:

| | `tunnel-upwards` 48 | `underwater-lab-segment` 29 | `tunnel` 25 | `tunnel-link` 22 | `tunnel-station` 8 | `underwater-lab-base` 5 | `tunnel-transition` 4 | `underwater-lab-end` 3 | `underwater-lab-transition` 1 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|

Totals: **85 `gridCells`, 30 `gridLinks`, 37 `baseLinks` with their sockets and volumes, 1
`baseTransition`.** That is exactly what this section says `GenerateDungeonBase` is blocked on, and
the sockets carry the local position, rotation and scale that
`position + rotation * socket.localPosition` needs.

43 MB and about four minutes at size 1000, versus the 1.03 GB of `rules-12345-1000`: the sweep hooks
the `Prefab` constructor and needs no world, so size buys nothing here.

**The socket transforms are now dumped as raw IEEE bits as well as decimals.** They are authored
values and most are exact — `4.5`, `0.7071068` — which is the reason to do it rather than a reason
not to: a decimal round trip that is right for every socket but one has the exact shape of the
Mountains residual, where the artefact could not distinguish a wrong input from wrong arithmetic and
that ambiguity cost weeks. Settled before the port reads any of it.


`probe/MonumentDump.cs` Harmony-patches `PlaceMonuments`, `PlaceMonumentsRoadside` and
`PlaceMonumentsOffshore`, then reads each instance's `ResourceFolder` field. The dungeon stages are
not patched, and their folder fields are not called `ResourceFolder` — the trace's `fields` block
spells them:

| stage | fields | resolved folders under `assets/bundled/prefabs/autospawn/` |
|---|---|---|
| `GenerateDungeonGrid` | `TunnelFolder` `StationFolder` `UpwardsFolder` `TransitionFolder` `LinkFolder` | `tunnel` `tunnel-station` `tunnel-upwards` `tunnel-transition` `tunnel-link` |
| `GenerateDungeonBase` | `EntranceFolder` `LinkFolder` `EndFolder` `TransitionFolder` | `underwater-lab-base` `underwater-lab-segment` `underwater-lab-end` `underwater-lab-transition` |

`rules-12345-1000/monuments.json` covers 23 folders and none of those nine: `monument/*` (17),
`mountain`, `power substations/small`, `tunnel-entrance`, `unique_environment/{canyon,jungle,lake,
oasis}`. `tunnel-entrance` is the four `entrance_bunker_*` **monuments** that carry
`DungeonGridInfo`, not the tunnel cells the grid is built from.

Size of the miss, from `traces/4500-1337-connect`: 407 `Dungeon` placements over 54 distinct ids and
57 `DungeonBase` over 15, drawn from **69 distinct prefabs** — `tunnel` 24, `tunnel-link` 18,
`tunnel-station` 6, `tunnel-transition` 4, `tunnel-upwards` 2, `underwater-lab-segment` 10,
`underwater-lab-end` 3, `underwater-lab-base` 1, `underwater-lab-transition` 1.

**What to capture.** Patch the two dungeon stages the same way, reading their own folder fields
instead of `ResourceFolder`, and dump per prefab id:

- `TerrainModifier[]` and `TerrainPlacement[]` (the layer writes themselves).
- `DungeonGridCell`: `North` `South` `West` `East`, `NorthVariant` `SouthVariant` `WestVariant`
  `EastVariant`, `AvoidNeighbours[].resourceID`, `Replaceable`.
- `DungeonGridLink`: `UpSocket`/`DownSocket` `localPosition` + `localRotation`, `UpType` `DownType`
  `Priority` `Rotation`.
- `DungeonBaseLink`: `Type` `Cost` `MaxFloor` `MaxCountLocal` `MaxCountGlobal` `MaxCountIdentifier`,
  plus its `Sockets` (`DungeonBaseSocket.Type`/`Male`/`Female` and each socket transform's
  `localPosition`/`localRotation`) and its `Volumes` (`DungeonVolume.bounds` center/size and the
  volume transform's `localPosition`/`localRotation` — `GetBounds` uses all four).
- `DungeonBaseTransition`: `Type` `Neighbour1` `Neighbour2`.
- The `EnvironmentVolume` set per prefab. `GenerateDungeonGrid.IsValidPrefabPlacement` calls
  `CheckEnvironmentVolumesBelowAltitude` / `InsideTerrain` / `CheckEnvironmentVolumes`, and
  `GenerateDungeonBase.Place` calls `CheckEnvironmentVolumesOutsideTerrain`; both gate placement,
  so a missing volume is a wrong grid, not a rounding error.

**What is already there.** `world.json`'s `spawnTimings` — present in every capture, including
build-287 `4500-1337-connect` — records each spawned dungeon prefab's full asset path, world
position, rotation and scale. That is a complete *placement* oracle for both stages, and it also
proves the rule arrays are non-empty: every `Dungeon`/`DungeonBase` record has
`cachedTerrainModifiers` and `cachedTerrainPlacements` as `{"$depth": "TerrainModifier[]"}` rather
than `null`. What it does not have is any of the fields above — `FieldWalker` stubs `Component` to
`{"$ref": "DungeonGridCell", …}` and never descends. Scoring against it also needs the prefab
harness §3 says does not exist yet.

### 7b. `TerrainPlacement`'s textures are NOT a capture gap — the guid resolves offline

A `terrainPlacement` record is `{ size, extents, offset, HeightMap, AlphaMap, WaterMap, SplatMask,
BiomeMask, TopologyMask, heightmap/splatmap0/splatmap1/alphamap/biomemap/topologymap/watermap/
blendmap }`, and each map is a `Texture2DRef` dumped as `{"guid": "0a20bb…", "_cachedObject": null}`.
That looked like a wall. It is not one: the guid is the *game's own* lookup key, and the table it
looks up in ships.

**The chain, all four links measured 2026-09-01 against the dedicated server install.**

1. `ResourceRef<T>.Get()` is `GameManifest.GUIDToObject(guid)`, and `GameManifest.Load()` reads
   `Assets/manifest.asset` — a `ScriptableObject` whose `guidPaths[]` and `prefabProperties[]` are
   guid → project path. It is in `Bundles/shared/content.bundle`, and
   `viewer/crates/rustmap-assets/src/manifest.rs` already reads it: **18321 guid paths, 41062 pooled
   strings**. `0a20bb20e275848f787e6880ee1bed3d` →
   `assets/scenes/prefabs/mountain/mountain_1/heighttexture.png`.
2. That path is an `AssetBundle` container key in `Bundles/shared/monuments.bundle` (858 asset
   paths), which resolves to a `Texture2D` path id.
3. The pixels are **inline**, not streamed: `m_StreamData` is `{offset 0, size 0, path ""}` and the
   object carries `image data` directly, so the per-bundle `.resS` skew does not even apply here.
   `m_IsReadable: true`.
4. `TextureData` — the only thing `Monument`/`Mountain` (the two concrete `TerrainPlacement`
   subclasses) use — is `tex.GetPixels32()` and nothing else. No sampler, no GPU path. Height is
   `BitUtility.DecodeShort` (**r = low byte, b = high byte; g and a are ignored**) through
   `Short2Float(s) = s * 3.051944e-05f`; topology is `DecodeInt` (little-endian i32 over rgba);
   splat/biome/alpha are `DecodeVector` (each channel / 255).

**Proof, `assets/scenes/prefabs/mountain/mountain_1/heighttexture.png`:** 2049x2049 `Rgba32`,
12 mips, 22386008 inline bytes of which mip 0 is 16793604 (= 2049² × 4; the remainder is exactly the
1024²-down mip chain). `fnv1a64(mip0) = 08efb90f9b5f4d75`, `fnv1a64(all) = bbadcd6b109ba18d`. The
decode self-validates: the short range over all 4198401 pixels is **0..32766**, and 32766 is
precisely `BitUtility.Float2Short(1.0f)` — full scale appears verbatim. Corners read 0, the centre
pixel reads `[37,0,116,1]` → 29733 → 0.9074345 of the prefab's 150 m `size.y`. 2070628 pixels are
non-zero, the mountain's footprint inside its square patch.

**Compression is not a problem for the maps that matter.** Format census over all 858 container
entries in `monuments.bundle`:

```
heighttexture    86 Rgba32                      splattexture0  85 Rgba32
topologytexture  84 Rgba32                      splattexture1  85 Rgba32
blendtexture     76 Rgba32                      watertexture   34 Rgba32
biometexture     73 Rgba32,  4 Rgb24,  7 Bc7
alphatexture     40 Rgb24,  23 Rgba32, 14 Alpha8, 1 Bc7, 1 Dxt1
normaltexture    73 Rgba32, 12 Bc7, 1 Dxt5      (TerrainPlacement never reads this one)
```

Every map read as **bit-packed** data — height, topology, both splats, blend, water — is
uncompressed `Rgba32`, essentially without exception: block compression would destroy the
`DecodeShort` packing. Mostly it is the two read as interpolated float vectors, alpha and biome, that
are ever block-compressed, and only on a minority; for those, bit-exactness would additionally depend
on matching Unity's BC7/DXT1 decode.

The census above counted only the textures one capture demanded. Over the whole bundle there is
exactly **one** counter-example — `excavator/excavator/terrain_clean_terrain_height.png` is `Dxt1` —
which cannot survive `DecodeShort` and so is either unreferenced or broken in the game too. The bake
carries it with the block-decoded flag set rather than dropping it. See docs/guides/PLACEMENT-BAKE.md.

**What this means.** Prefab terrain *textures* are a **bake**, not a capture: one offline pass over
`content.bundle` + `monuments.bundle` produces them, keyed by guid, for every prefab at once. Only
the scalar records of §1/§7a have to come from a probe run. It also means §1's sixty blocked terrain
writers are blocked on §1 alone.

That bake now exists — see [PLACEMENT-BAKE.md](../guides/PLACEMENT-BAKE.md). 597 entries, 298 MB, read by
`worldgen/src/placementmaps.rs` and verified by `worldgen-lab placements`.

**And the dungeon cells appear not to use placements at all.** The whole manifest holds **113**
`heighttexture.png` paths; none is under a `tunnel`/`underwater-lab` cell folder — the only
tunnel-adjacent ones are the entrance monuments (`tunnels/entrance` at 64x64,
`train tunnel entrance/train_tunnel_entrance_a` at 513x513, `military tunnels/military_tunnel_1`).
`monuments.bundle`'s container likewise has directories for every monument, mountain and unique
environment and none for the 69 dungeon prefabs. So `GenerateDungeonGrid`'s
`height topology splat alpha` is most likely `TerrainModifier` work — scalars — and §7a's capture
alone would unblock both stages. That is an inference from an absence; §7a's dump is what would
settle it.

**Consequence:** neither dungeon stage is a porting job until 7a lands. No stage was registered on
`lane-dungeon`; a registered stage that claims a layer it cannot compute would score `bit-exact` on
the eleven-stage no-oracle path at size 1000 and be wrong at 4500.

### 7c. The run half — CLOSED 2026-09-03, without a capture

7a and 7b are the *asset* half: what the dungeon prefabs are. The other half is the **run** state —
which entrances existed when each stage began — and that is what actually kept both stages patched
under `worldgen chain`. `dungeon.json` is in 12 of the 25 traces and `env_volumes.json` in 12, and
`1000-12345-all2`, the trace the chain walks, has neither.

**A trace does not need its own.** Worldgen is deterministic in `(seed, salt, size, build)`, so
another capture of the same world holds the same run state. Six captures of `12345`/`1000` —
`full`, `dungeon`, `all2b`, `envvol`, `procobj`, `mods` — carry byte-identical `dungeon.json`
records; `negzero` and `full3` differ only in the sign of a zero, which is `NegativeZeroConverter`
arriving rather than the world moving. `worldgen/src/formats/runstate.rs` borrows on exactly that key and
names every rejected candidate when nothing matches.

The key is the whole point. `placer::sibling_dump` takes the first sibling that has the file, which
is right for the asset dumps it serves and would be a quiet disaster here: a `dungeon.json` from
another seed names real prefabs at plausible coordinates, and nothing downstream would look wrong.
Audited 2026-09-03 — every remaining `sibling_dump` call site reads `decor.json` or
`dungeonrules.json`, both asset state, both correct unkeyed.

**The borrow is checked against the trace that is running, not trusted** (`dungeonrun.rs`):

- **Grid entrances are already in `landmarks.json`.** `Snapshots.WriteLandmarks` dumps
  `DungeonGridEntrances` beside the monuments, per boundary, in every trace — the same list in the
  same order the dump walks. Name, position and rotation are compared outright.
- **Base entrances are not, but they are derivable.** A `DungeonBaseInfo` is the
  `moonpool_1200x1500_{1,2,3}way` child of an `underwater_lab_{a,b,c}` monument, and its world
  transform is the monument's translated by exactly `(0, 8, 0)` with the rotation unchanged.
  Measured across `1000-12345-negzero`, `1000-12345-full`, `4500-1337-full2` and `4500-4242-all` —
  three sizes, three lab variants — bit-exact offset, equal quaternions. `underwater_lab_d` is in
  the library but has never been placed in a captured world. The trace-backed test in
  `dungeonrun/tests.rs` re-derives this on every capture that can answer, so the day the game
  re-authors that child it fails there rather than in a tunnel network.
- **Completeness comes from the monuments.** Matching each entrance to a lab proves no entrance is
  spurious, not that none is missing; comparing the two captures' monument lists at the boundary
  rules the second out, because a lab one run placed and the other did not has to show up there
  first.

**Having the file is not answering with it, and that is where both stages failed first.** The dumps
grew fields over the weeks. Only 2 of the 8 captures of `12345`/`1000` hold a `GenerateDungeonGrid`
record at all — the grid half of the dump landed after the base half — and the oldest of them,
`1000-12345-all2b`, has a 631 MB `dungeonrules.json` with no `DungeonBaseLink` in it. Name order
hands back exactly that capture, so the first run with the borrow in place failed at
`dungeon.json holds no GenerateDungeonGrid record` and at `module_900x900_2way_moonpool.prefab has
no DungeonBaseLink`. `runstate::candidates` is therefore ordered **newest first** and every caller
passes a predicate that opens the candidate and looks (`runstate::answers_with`, a streamed
substring scan — parsing twelve 631 MB dumps to find that eleven predate a field is not a search,
it is the whole run).

**The oracle has a vintage too.** With the inputs borrowed, `GenerateDungeonGrid` scored 3 of 20 —
and all 17 misses were `-0.0` against `0.0` in the rotation's x and z, with position, id, scale and
the y angle exact. `1000-12345-all2`'s `prefabs.json` predates `NegativeZeroConverter` and holds 0
negative zeros where `1000-12345-full3`'s holds 131; the two files differ by exactly 131 bytes, one
per dropped sign. Scoring against the first measures the converter, not the port. So the stage
picks an oracle from a capture of the same world that *can* record the sign
(`runstate::records_negative_zero`, a whole-token test — `-0.04` appears in 26 of the 27 captures,
so `contains("-0.0")` calls every one of them capable). Against that oracle the stage is 20/20 bit
for bit. This is not the zero-sign tolerance BIT-EXACT-METHOD §3 rules out: the miss is still a
miss, the capture is just one that can write down the answer.

A capture is still the only answer for a world nobody has captured, which is why the `MAPX_*`
recipes stay in the blocked messages.

**Where this leaves the two stages**, under `worldgen chain`:

| | `1000-12345-all2` | `4500-1337-connect` |
|---|---|---|
| `GenerateDungeonBase` | `ok` — 54/54 segments, 1 entrance and 5 monuments agree | `ok` — 1 entrance and 129 monuments agree |
| `GenerateDungeonGrid` | `ok` — 20/20 `Dungeon` prefabs, bit for bit | refuses at phase 7 — rails exist at 4500 and the replacement filter is unported |

The 4500 grid row is the pre-existing `spawn::REPLACEMENT_BLOCKER`, now reached rather than
approached: the stage gets all the way through phase 6 on borrowed run state before it hits the one
thing that is genuinely not written.

**Phase 7 landed 2026-09-06 (`f2981f9`), so that last row is closed.** `GenerateDungeonGrid` places
**407/407 `Dungeon` prefabs exactly** at 4500 on `4500-1337-connect`, with two rail replacements at
233 m and 417 m. `REPLACEMENT_BLOCKER` is gone.

**And the stage is bit-exact on five layers at both sizes as of the same day.** The terrain residual
it landed with was not a capture gap either: `World.SpawnPrefab` runs `ApplyTerrainPlacements`
*and* `ApplyTerrainModifiers`, and the port did only the second. See docs/status/COVERAGE.md §8. The only
external dependency is the `TerrainPlacement` texture bake, which this file's §1 already covers and
which the 2026-09-04 update invalidated for every stage that needs one, not just this one.

`GenerateDungeonBase` is **not** affected by that fix — no `underwater-lab-*` prefab carries a
`TerrainPlacement`, so its `segmentsTotal mismatch: 5/58` had a different cause and the two must not
be folded together.

**That cause was found on 2026-09-08 and it was not the port: `54/54` at 1000 and `58/58` at 4500.**
A `linkId` is a **Unity instance id**, minted per process in load order. `dungeon.json` is resolved
world-keyed while `dungeonrules.json` is asset state resolved newest-first, and on every trace
carrying neither file the two searches landed on **different captures** — so the stage compared a
correctly chosen link against an id minted in another process. Traced to the byte: `ours 3105822`
occurs only in `1000-12345-alpha/dungeonrules.json`, `game 3106080` only in
`1000-12345-full3/dungeon.json`. `dungeon_base::link_rules_path` now takes the rules from beside the
`dungeon.json` being scored, and degrades the link half of the comparison when it cannot.

The table two rows up was already reporting `54/54` for `worldgen chain` on `1000-12345-all2` while
`verify` reported `5/54` from the same binary — the chain resolves both dumps together and always
did. **Two harnesses disagreeing about one stage was the discriminator, and it sat in this file
unremarked**; a stage that scores differently under `chain` than under `stage` is reporting on its
inputs, not on itself.

What survives is one capture limitation, now graded DEGRADED rather than FAIL: `1000-12345-alpha` is
the only trace holding both dumps from one run, and **its probe predates `NegativeZeroConverter`** —
0 literal `-0.0` in its `dungeon.json` against 23 in the older `1000-12345-full3`. Its last two rows
are a `-0` the capture cannot record. Newer is not the same as more faithful.
