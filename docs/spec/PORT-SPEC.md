# Rust worldgen port spec — build 286

Everything here was observed on a live `RustDedicated` (protocol 286, Unity 6000.3.15) by
`probe/`, not inferred from decompiled source. The traces named below were build-286 captures and
are deleted. The current target and corpus state are in
[TARGET-BUILD](../status/TARGET-BUILD.md); the live fixtures are the rows of
`scripts/verify/verify-all.sh` and `scripts/verify/mapcheck.sh`.

Seed 1337 at size 4500 was generated twice from the same inputs and produced an identical
6426-record trace, so generation is deterministic under `(seed, size)` on a fixed build.

Full ordered stage list with per-stage timings at both sizes: [STAGE-GRAPH.md](STAGE-GRAPH.md).

## 1. Inputs

```
generate(seed: u32, size: u32, salt: u32, config: WorldConfig) -> WorldData
```

`salt` is a real, separate input — observed `1`, and it does **not** appear in the `.map`
filename (`proceduralmap.<size>.<seed>.<build>.map`), so a port keyed on `(seed, size)` alone is
silently wrong if salt is ever non-default. `World.SaltIdentifier()` is `sha1_salt`;
`World.SeedIdentifier()` is `<sha1>_<build>_<identity>` and is save-file naming, not generation
input.

`WorldConfig` is Facepunch's documented customisation surface (`+world.configfile`,
`world.configstring`). Observed defaults:

```
PercentageTier0/1/2                    0.3  0.3  0.4
PercentageBiomeArid/Temperate/         0.4  0.15
  Tundra/Arctic/Jungle                 0.15 0.3  0.5      <- sums to 1.5: weights, not fractions
MainRoads SideRoads Trails Rivers      true
Powerlines AboveGroundRails            true
BelowGroundRails UnderwaterLabs        true
PrefabBlacklist PrefabWhitelist        []
```

`TerrainMeta.BiomeAxisAngle` is **generated, not constant** — 292° at seed 12345, 51° at seed
1337. Biomes are not north/south aligned; any port that hardcodes an axis is wrong.

## 2. Stage graph

90 logical stages, run in a fixed order. `ProceduralComponent.Process(uint seed)` is abstract and
each of the 56 subclasses overrides it; the executing list lives in `WorldSetup.ProceduralObjects`
as **scene data**, which is why it cannot be recovered by decompiling.

**The graph is size-invariant.** Runs A and B produced the same 91 records, the same 90
`ShouldRun` calls, and zero skips. Size changes what each stage *does*, never which stages run.

Seven of the 56 subclasses never execute on either size and are not part of the procedural
pipeline on this build: `GenerateCliffSplat`, `GenerateDecorTopology`, `PlaceEntitiesOffshore`,
`PlaceMonument`, `PlaceMonumentsRailside`, `ProcessMonumentNodes`, `ResetPlacementMap`.

A second, unseeded tier runs interleaved — `ProceduralObject.Process()` (no seed argument), i.e.
deterministic per-placed-object terrain edits. This tier is what scales with world size:

| | A (1000) | B (4500) |
|---|--:|--:|
| seeded `ProceduralComponent` stages | 91 | 91 |
| unseeded `ProceduralObject` calls | 118 | 6245 |
| `AddToHeightMap` / `AddToWaterMap` / `AddToAlphaMap` / `MaterialSetup` | 116 / 0 / 2 / 0 | 6080 / 142 / 21 / 2 |

Because `ProcessMonumentNodes` never runs, `MonumentNode.Process(ref uint seed)` — the one
by-reference, mutable-seed entry point in the pipeline — is never exercised. There is no
sequential seed chain to reproduce.

## 3. Seed derivation

```
stageSeed(i) = worldSeed + i        // i = 0-based index over the 90 logical stages
```

Verified on both traces: run A `12345 → 12434`, run B `1337 → 1426`, strictly `+1`, and
`seedOut == seedIn` for all 91 records. No hashing, no shared RNG state between stages, and no
need to instrument `Random` at all.

Caveat when reading `stages.json`: one extra record appears at a duplicate seed because
`PlaceJungleVines` overrides `PlaceDecorUniform.Process` and calls `base`, so both patches fire
for one invocation. Distinguish with `declaredOn`: same `type` + same `seedIn` + different
`declaredOn` is one logical stage, not two.

## 4. Constants — two distinct sources

This split determines the port order and is the single most useful structural finding.

**Some terrain-field stages carry no scene data.** `GenerateHeight` and `GenerateErosion` expose
only the five inherited `ProceduralComponent` fields (`Mode`, `Disabled`, `Description`,
`HideInMapCreator`, `MapCreatorCategory`). Their parameters are in compiled code and need no
runtime capture — but see §4a: for four of them "compiled code" means x86-64, not IL.

**Do not generalise that to every terrain stage, and never trust a C# field initialiser.**
`GenerateCliffTopology` also writes only a map, yet carries `KeepExisting`, which the class
initialises to `true` and the scene overrides to **`false`** — recorded that way in `stages.jsonl`
at both sizes, and the arm it selects (`RemoveTopology(x, z, 2)`) really runs. A port that read the
decompiled default would be wrong while looking right. Read the captured `fields` for the order you
are porting; the decompiler shows what the class was compiled with, not what the scene instantiated.

**Placement/layout stages carry all of it**, split again between scene-serialised instance fields
and class-level statics (mostly `const`). Captured in `traces/*/stages.json` (`fields`) and
`traces/*/statics.json` (28 classes). Examples:

```
GenerateRoadLayout   RoadWidth 10   TrailWidth 4   InnerPadding 1  OuterPadding 1
   (static/const)    InnerFade 1    OuterFade 8    RandomScale 0.75
                     MeshOffset 0   TerrainOffset -0.125   MaxDepth 100000
GenerateRiverLayout  Width 8   InnerFade 16  OuterFade 64  MeshOffset -0.5  TerrainOffset -1.5
GenerateRailLayout   Width 4   InnerFade 1   OuterFade 32  RandomScale 1    MaxDepth 250000
PlaceMonuments       Attempts 10000  GroupCandidates 8  IndividualCandidates 8  MaxDepth 100000
PlaceCliffsUniform   rotation_z 0..12 step 4    rotation_x 0..12 step 2
GenerateDungeonBase  MaxDepth 3  MaxFloor 2  VolumeExtrude ±0.01
```

`PlaceMonuments` is **one class with 18 scene-configured instances**, not one stage — the log's
`Harbors`, `Fishing Villages`, `Main Monuments`, `Tunnels`, `Underwater Labs`, `Lighthouses` and
so on are all `PlaceMonuments` with different fields. Each instance carries `ResourceFolder`,
`TargetCount`, `MinWorldSize`, `MinDistanceSameType`, `MinDistanceDifferentType`,
`DistanceSameType`/`DistanceDifferentType` modes, a `SpawnFilter` (splat/biome/topology bitmasks),
and a `TargetCountWorldSizeMultiplier` `AnimationCurve`. Same pattern for `PlaceDecorUniform` (10
instances), `PlaceDecorWhiteNoise` (4), `PlaceDecorValueNoise` (4), `PlaceRoadObjects` (3).

`MinWorldSize` is **not** enforced by `ShouldRun` — `PlaceMonuments(mountain)` has
`MinWorldSize 5000` and still ran at size 1000 and 4500, placing nothing. Gating is internal to
`Process`.

`TargetCount 0` on several instances (harbor, fishing_village, xlarge/large/medium/small,
tunnel-entrance, tiny, jungle_ruins, lighthouse) still produces placements. Resolved in §7: the
count is a **cap, never a quota**, and zero disables it.

## 4a. Half the pipeline is native, not IL

`GenerateHeight`, `GenerateBiome`, `GenerateTopology` and `GenerateSplat` are each a single
`DllImport` wrapper. There is no algorithm in `Assembly-CSharp.dll` to decompile:

```csharp
[DllImport("RustNative", EntryPoint = "generate_height")]
static extern void Native_GenerateHeight(short* map, int res, Vector3 pos, Vector3 size,
    uint seed, float lootAngle, float tier0, float tier1, float tier2,
    float biomeAngle, float arid, float temperate, float tundra, float arctic);
```

`RustDedicated_Data/Plugins/x86_64/RustNative.dll` (1.6 MB, 105 exports) imports only `KERNEL32`,
`PSAPI` and the CRT — no Unity — so it is callable from any x86-64 process. `worldgen-lab layers` does
exactly that and reproduces all four layers **byte-for-byte** at size 1000 and 4500. See
[worldgen/README.md](../../worldgen/README.md).

The export list also names the noise basis the generators are built on: `snoise1/2`, `sdnoise1/2`,
`ridge`, `billow`, `turbulence`, `sharp`, `jordan`, each with `_iq` and `_warp` variants at 32 and
64 bit. The 32-bit set is re-exposed to managed code by `NativeNoise` and is the primitive library
a reimplementation would have to match first.

Five `transfer_monument_*` and four `transfer_mountain_*` exports also exist
(`height`/`biome`/`splat`/`topology`/`alpha`). **No managed `DllImport` references them** — the
only four `RustNative` imports in `Assembly-CSharp` related to worldgen are the `generate_*` pair
above, so monument stamping is not routed through them from C#. Whether `generate_*` calls them
internally, or whether they are dead, is unresolved and matters for step 4.

Consequences:

- Steps 1 and much of 4 are **solved, not ported**: bit-exactness is free and immune to the
  monthly churn in these stages, because the algorithm is never re-read.
- The cost moves to a hard constraint: **Windows/Linux x86-64 with Facepunch's binary present**.
  This cannot run in a browser, so the WASM viewer path still needs a reimplementation — for
  which `worldgen-lab layers` is the differential oracle.

## 5. Expected output

`WorldData { size, maps[], prefabs[], paths[] }`, serialization version **10** on build 286
(the public RustMapMaking wiki documents 9).

**Layers** — raw bytes in `traces/*/layers/`, read from `World.GetMap(name)` in memory, so no
LZ4/protobuf container parsing is involved:

| layer | 1000 | 4500 |
|---|--:|--:|
| `terrain` `height` `water` | 2 101 250 | 33 570 818 |
| `splat` | 2 097 152 | 33 554 432 |
| `biome` | 1 310 720 | 20 971 520 |
| `topology` | 1 048 576 | 16 777 216 |
| `alpha` | 262 144 | 4 194 304 |

**Prefabs** — `{category, id, position, rotation (euler deg), scale}`. 968 at size 1000, 33 873 at
4500 across 48 categories (`Decor` 31 181, `Road N`, `River N`, `Powerline N`, `Monument` 81,
`Dungeon`, `DungeonBase`).

`world.json`'s `spawnTimings` is strictly richer than `prefabs.json` and worth using as the
primary reference: same 33 873 entries, but with the **prefab asset path** per id
(`1272520358` → `assets/bundled/prefabs/autospawn/unique_environment/canyon/ue_canyon_c.prefab`,
260 distinct prefabs) plus a quaternion rotation.

**Paths** — 135 at size 4500, 11 174 spline nodes total. Per path:
`{name, spline, start, end, width, innerPadding, outerPadding, innerFade, outerFade, randomScale,
meshOffset, terrainOffset, splat, topology, nodes[], hierarchy}`. Note the per-path values differ
from the class constants and from each other:

```
Road 0     1480 nodes  width 12  splat 128  topology 2048     spline true    <- main road
Road 19     238 nodes  width 10  splat 128  topology 2048     spline true    <- side road
Road 50     203 nodes  width  4  splat   1  topology 2048     spline true    <- trail
Rail 0     1305 nodes  width  4  splat 128  topology 524288   spline true
River 0     327 nodes  width  8  splat 128  topology 16384    spline true
Powerline    …  nodes  width  0  splat   0  topology 0        spline false
```

## 6. Port order

Ranked by dependency, then by whether constants are already in hand.

1. ~~**`GenerateHeight` → `GenerateBiome` → `GenerateTopology` → `GenerateSplat`**~~ — **done**,
   via `worldgen-lab layers`, bit-exact at both sizes. Not a port: the four stages are native (§4a). 1.6 s
   for a full 4500 map's four layers.

   Two things this step got wrong before it was run: these stages cannot be decompiled at all, and
   they cannot be validated against `layers/*.bin` — that file holds the **final** map, after
   erosion and every placement stage has rewritten it. Validation needs per-stage snapshots, which
   the probe now emits (§8).
2. ~~**`GenerateErosion`** (stage 10)~~ — **done**, `worldgen-lab erosion`, bit-exact at size 1000
   (2101250 bytes) **and 4500** (33570818 bytes).

   Exact at **state** level too, not just output: all six intermediate arrays (height, water,
   sediment, velocity, flux, angle) match after every one of the 512 iterations at size 1000.
   A real port: 512 iterations of a shallow-water hydraulic sim over 14 Unity Jobs, all
   `[BurstCompile(FloatMode = FloatMode.Deterministic)]`, which is why bit-exactness was reachable.

   Notes for the stages that follow:
   - The stage takes a `seed` and never reads it. Erosion is a pure function of the height and
     topology maps — no RNG to reproduce.
   - `math.min`/`math.max` return the *first* argument when the second is NaN, and the flux step
     depends on it (`min(1, 0/0)` must be 1). `math.normalize` multiplies by `1/sqrt`, not divides.
   - `TileCalculateAngleMap` normalises the gradient, takes its squared length, normalises again,
     then divides by that square. Transcribing it as the cosine it resembles put 0.8% of cells out
     by up to 1 m — the only bug in the port, and the reason a byte-diff is the acceptance test.
   - **`FloatMode.Deterministic` means Burst's own math library, not the platform's.** Substituting
     `sin`/`acos` in f32 or f64 gives the same *quantised* map at size 1000, which is why this
     initially looked settled — it is not. Measured against the probe's angle map (a million exact
     argument/result pairs, `worldgen acos`), libm `acos` is one ulp **below** Burst's on 27% of
     erosion's arguments and never above. A SLEEF `acosf` polynomial matches 1046529/1046529,
     as does `pi/2 - asinf(x)` — but only on iteration 0's arguments; calibrating against iteration
     76 separates them (SLEEF 100%, `pi/2 - asinf` 99.995%). Burst's `acos` is SLEEF's `xacosf`,
     transcribed from `src/libm/sleefsimdsp.c`, **including its association**: `u * (x2 * x)`, not
     `(u * x) * x2`. Getting that association wrong was worth 76 iterations of agreement followed by
     one-ulp drift, and nothing at all in the final map — which is exactly why the per-iteration
     trace exists. SLEEF's `sinf` matches too, and both polynomials are evaluated **unfused** —
     fusing breaks the sediment map by iteration 2.
   - **Burst runs with denormals disabled.** One flux lane in 512 iterations at size 1000 came out
     4e-39 here against Burst's exact 0. Modelled as `mathx::ftz` at the flux store (`--quirks no-ftz`).
   - **`math.csum(float4)` is a pairwise horizontal add**, `(x+y)+(z+w)`, not the left-to-right
     `((x+y)+z)+w` that Unity's C# source shows. This one change took size 4500 from 146 wrong cells
     to 23 and makes the whole flux/water/velocity state exact on iteration 0. Any `csum`/`dot` over
     a SIMD vector should be assumed pairwise until measured.
   - **Burst does not contract to FMA** at any site tested here (`flux + DT*pressure`,
     `water + net*invArea`, `velocity + delta*DT`): forcing an FMA leaves flux unchanged and makes
     water wrong. The `vfmadd` density of `lib_burst_generated.dll` is not evidence about a
     particular expression. `--quirks` keeps each of these switchable rather than assumed.
   - `TileCalculateAngleMap` builds its sample indices as a **`float4`** and casts back to `int`, so
     above 2^24 they round to even and it reads the wrong cell. Harmless below res ~4096; at res
     4097 (size 4500) it affects the top two rows.
   - Single-threaded it is ~17 s at size 1000 and ~5 min at 4500; `--threads 0` (one per core) cuts
     that to ~4 s and ~60 s. Output is identical at any thread count by construction — every pass
     writes only its own index and reads only arrays it does not write.
   - At size 1000 the stage-1 height output is **byte-identical** to erosion's real input, so the
     two ported stages already chain end to end there: the five `PlaceMonuments` instances between
     them (mountain, canyon, jungle, lake, oasis) place nothing at that size. At 4500 they take
     210-296 ms each and do change the map, so the chain has a genuine hole until step 4.
3. **Layout stages** — **in progress**, `worldgen-lab rivers`. Not one tier of work: of the seven,
   only `GenerateRiverLayout` is portable today. The other six pathfind between
   `TerrainMeta.Path.Monuments` over a `TerrainPath.Create*Costmap(ref seed)`, so they are blocked
   on step 4 — the ranking above understated this.

   Orders are the trace's own, as `--order` and `snapshots/<order>-<Stage>/` use them — **not**
   STAGE-GRAPH row indices, which are half this. See docs/spec/STAGE-GRAPH.md.

   | stage | order | monuments | seed |
   |---|--:|:-:|:-:|
   | `GenerateRiverLayout` | 23 | no | never read |
   | `GenerateRailRing`/`RailLayout`/`Branching`/`Siding` | 47/51/53/55 | yes | yes |
   | `GenerateRoadRing`/`RoadLayout` ×2 | 67/69/71 | yes | yes |
   | `GeneratePowerlineLayout` | 87 | yes | yes |

   None of them is Burst-compiled, so none of step 2's findings carry over. What replaces them:

   - **Mono evaluates managed float expressions at double precision**, narrowing only where the CLI
     forces it — a `float` return, a store into a `float` field, an argument bound to a `float`
     parameter. C# permits this explicitly. Measured on `TerrainHeightMap.GetHeight` at the game's
     own five river start points: pure f32 reproduces 2 of 5, double-with-narrowing reproduces
     **5 of 5**. This is the layout-stage counterpart to "Burst substitutes its own math library",
     and it applies to every remaining managed stage. `unity.rs` is built around it.
   - **Native code is not double-widened.** `Vector3.Slerp` is
     `[FreeFunction("VectorScripting::Slerp")]`, i.e. C++, where float arithmetic stays float.
     Using the managed (widened) helpers inside it scored 2.1% bit-exact; f32 throughout scored
     6.8%. The two precision models have to coexist in one port — see `unity/slerp.rs` vs `unity.rs`.
   - `Vector3Ex.SqrMagnitude2D` is the XZ plane, but the *pruning* pass compares full 3D
     `sqrMagnitude` against the same 67600 constant. Different metrics, same literal.
   - `GetTopologyRadius` compares a squared distance in **cells** against a radius in **metres**.
     Reproduced verbatim; at side res 2048 it makes the disc test a no-op over its bounding box.
   - `GetBiomeMaxType(...) == 16` is **jungle**, not arctic — `IndexToType(i)` is `1 << i` and
     `TerrainBiome.JUNGLE` is 16. Jungle-mouthed rivers bypass the per-map count cap, which is why
     size 4500 keeps 5 rivers against a cap of 3.
   - The meander does **not** compound: `normalized.Rotate(...)` is assigned to a local, so the
     sine sweep oscillates about the downhill heading rather than spinning the walker. Writing it
     back killed 134 137 of 142 670 walks on self-intersection and produced zero rivers.

   **Status: bit-exact.** 5 paths, 1,364 nodes, byte-identical to the game on two independent
   traces. Every one of the 250,000 candidate walks matches the game's own position stream step for
   step (1,106,944 positions, `worldgen-lab walk`).

   Getting there needed `Vector3.Slerp`, `HeightMapData.GetNormal` and `TerrainHeightMap.GetHeight`
   exact first, then four applications of the narrowing rule above — and note that the rule was
   already written down here while `unity.rs` still spelled three of the four sites in f32.
   Documented is not applied. The four: `Mathf.Lerp`/`LerpUnclamped` (no narrowing point inside the
   body at all), `Vector3.Lerp` (per component, at the field store), the product handed to
   `Vector2Ex.Rotate` (at the call), and `GetHeight01`'s `num12` (a local). `Vector2Ex.Rotate`
   itself, `Vector3.Angle` and `Vector2.Lerp` already matched — confirmed by reading, not by
   testing. See docs/guides/BIT-EXACT-METHOD.md.

   Size 1000 produces **zero** rivers and exactly one path in total (`Road 0`), so it cannot
   validate this stage; 4500 is the fixture.
4. **`PlaceMonuments` ×18** — **bit-exact** (status: README.md), scored by `worldgen-lab replay`;
   the order-by-order notes below record how it got there. `Process` is decompiled; the
   shape is 8 group attempts × every prefab × up to 10 000 candidate positions. The gates and the
   scoring expression are transcribed verbatim in [PLACEMENT-SPEC.md](PLACEMENT-SPEC.md).

   **Orders 13, 15, 17 and 19 are bit-exact** against `traces/4500-1337-ue` — 53,118 draws and
   1,796 scored candidates, every field including the candidate rotation, with the placed monuments
   matching the world dump. `task verify:all` covers them; the row per order is discovered from the
   trace, so a wider capture widens the table without a script change. Orders 35+ are untouched and
   need the placement map (below).

   It does **not** keep the best-scoring candidate per prefab, which an earlier reading of this
   section claimed. The score test `num9 <= num7` runs *before* the expensive gates, so what is
   kept is the first strictly-improving candidate that then passes them; the attempt loop breaks
   after 8 acceptances, or after the **first** when `DistanceDifferentType == DistanceMode.Any` —
   which is the enum's zero value and the serialised default on most instances. Ties keep the
   earlier group (`num > num2`).

   **Each stage is independently seeded.** `WorldSetup` runs `uint seed = (uint)(World.Seed + i)`
   where `i` is the stage index, so no stage's RNG depends on any earlier stage's draw count. The
   18 instances chain only through world state, which means any one can be attacked in isolation
   given a snapshot of its input. That is what makes this tractable at all.

   The isolation is exact for the RNG and weaker for the score: `GetDistanceInfo` iterates
   `TerrainMeta.Path.Monuments` and `Path.DungeonGridEntrances`, which accumulate across every
   earlier monument stage. Those two lists are part of a stage's input snapshot, not just the maps.

   | order | folder | target | minWS |
   |--:|---|--:|--:|
   | 11 | mountain | 1 | 5000 — never runs at 4500 |
   | 13/15/17/19 | canyon / jungle / lake / oasis | 2/3/2/2 | 4000/0/4000/4000 |
   | 35-45 | harbor, fishing_village, military_bases, arctic_bases, xlarge..small, tunnel-entrance | 0-1 | 0 |
   | 59-65 | tiny, jungle_ruins, swamp, ice_lakes | 0-3 | 0 |
   | 97/99/147 | cave, underwater_lab, lighthouse | 10/1/0 | 0 |

   **Start with an early instance.** `SpawnFilter.GetFactor` returns 0 wherever
   `TerrainMeta.PlacementMap` is set. **Measured**: `placement.bin` is all zeros in every snapshot
   at orders 13-19, both `-in` and `-out`, so the filter is a no-op there and those four stages need
   no placement map at all. The rail and road stages at orders 47-71 write it, and `ResetPlacementMap`
   clears it; which stage first makes it non-zero — and therefore what orders 35-45 actually see — is
   **not established by the current corpus** and needs a capture that snapshots it later. Do not
   assume the monument stages stamp it: at 13-19 they demonstrably do not. `placement.bin` is part of
   the snapshot so this stays measurable.

   What the port needs, and where it stands:

   - **The RNG stream** — `SeedRandom.Range(ref,float,float)` and `Value` are ported. Each attempt
     draws exactly three values (x, z, filter roll) in a fixed order, so the draw stream *is* the
     attempt stream. `MonumentTrace` records it; `worldgen-lab replay` scores against it. `Shuffle`
     draws from the *integer* overload, deliberately not hooked, so the first record's pre-state is
     a direct check on the prefab ordering.
   - **A third regime crossing**, beyond GJK: a `TerrainFilter` with `CheckTopologyRadius > 0`
     routes into `TerrainTopologyMapJobs.GetTopologyRadiusJob`, which is
     `[BurstCompile(FloatMode = FloatMode.Deterministic)]` — true f32, not Mono-widened, while the
     `Index` bounds arithmetic around it is managed. This is the same function as the
     cells-versus-metres comparison noted under step 3.
   - **Prefab priority is asymmetric**: no `PrefabParameters` means `PrefabPriority.Low` (1), and a
     present one means `Priority + 1`. `MonumentDump` applies that fallback, so `monuments.json`'s
     `priority` is already the resolved value and the port must **not** add the one — see
     PLACEMENT-SPEC §1. The score is `100000 * priority^4`, so an off-by-one here is not a
     tiebreak, it is a different answer by up to 81x.
   - **`SpawnFilter`** — ported (`prefab/spawnfilter.rs`), along with the normalised-coordinate map
     accessors and two new maps it needs: `TerrainSplatMap.GetSplat` (bilinear, unlike every other
     side-res sampler) and `TerrainPlacementMap.GetBlocked`.
   - **Prefab metadata** — captured by `MonumentDump` into `monuments.json` rather than read from
     the asset bundles: `viewer/crates/rustmap-assets` reads meshes, textures and paths but has no
     GameObject/Transform/MonoBehaviour resolution, and building that is a subsystem in its own
     right. The ten types in `unhandled.txt` were not a depth cap: the rules are not components on
     the GameObject at all, and `GetComponentsInChildren` returns empty arrays for every one of
     them. They live in `PrefabAttribute.Library`, reachable only via `Attribute.FindAll<T>(ID)` —
     which is what every `Apply*`/`Check*` on `Prefab` reads.
   - **`ApplyDecorComponents`** — ported (`prefab/decor_component.rs`), all four component types. These draw, but
     **not from the stage seed**: each derives its own from the candidate position,
     `pos.Seed(World.Seed) + n`. That is what the unexplained runs in the draw stream were.
   - **`ApplyTerrainAnchors`** — ported (`prefab/terrainanchor.rs`), plus `Quaternion` (`unity/quat.rs`).
   - **`OBB.SqrDistance` is `GJK.Distance2`, a Burst direct-call** — the candidate score is driven
     by an iterative convex-distance algorithm in native code. Not managed, so §2's Burst rules
     apply rather than the narrowing rules. Fully specified in docs/spec/GJK-SPEC.md, `Tetrahedron` body
     included, and **ported** in `unity/gjk.rs` — the `OBB` constructor under the managed rules,
     `Distance2` in true f32, with the boundary between the two regimes at the call itself.

     **Status: bit-exact.** 120,000 / 120,000 against the game's own answers, all six designed
     groups at 100%, first run (`MAPX_GJK_TRACE` + `worldgen-lab gjk`, §8). No closed form could have
     established that: the tail is `(s*s)/num` on an unnormalised normal, so it lands a couple of
     ulps off the true gap even on exact integer inputs, and on the `grazing` group the two
     supports cancel to a relative error of ~1e-3. Both are properties of the algorithm rather
     than defects.

     A clean sweep on a function with nineteen sign tests is the result that most deserves
     distrust, so three deliberate breakages were scored against the same answers: the support tie
     rule (`>` → `>=`) costs 1.8% of `monument`, the tail written `s*(s/num)` costs 34% of
     `grazing`, and one corner reassociated to `p + (r+u) + f` costs 7.6% of `rotated`. **Only
     `rotated` catches that last one** — `monument`'s Y-only rotations keep its corner sums exact,
     so a corpus of realistic boxes alone scores 100% on a genuinely wrong association. That is the
     case for designed groups over recorded ones, in one measurement.

     Two things to carry into the scoring port:
     `Distance2` is **not symmetric**, and `GetDistanceInfo` always calls it with the
     already-placed box as receiver (`placed.SqrDistance(candidate)`); and `MonumentInfo.obbBounds`
     is built by the **3-argument** `OBB` constructor, with no scale, where the candidate uses the
     4-argument one.
   - **`AnimationCurve.Evaluate` does not need porting.** All 18 stages carry one of three curves,
     and every one is a step function: 14 are `Constant(1000, 6000, 1)`, and the other four use an
     `+Infinity` tangent, which Unity's native evaluator treats as "hold the left value". So
     `TargetCountWorldSizeMultiplier.Evaluate(World.Size)` is exactly `1.0`, or `0.5` below a
     threshold of 4500 (jungle/lake/oasis) or 5000 (canyon). The tripwire, if Rust ever changes a
     curve: any keyframe with a finite non-zero tangent, or any `weightedMode != None`.
   - **The scoring chain is ported and exact.** `GetDistanceInfo` (`distanceinfo.rs`), the score
     (`monumentscore.rs`), `CheckPlacement` (`checkplacement.rs`) and the attempt loop
     (`placement.rs`) reproduce **118 / 118** candidates of the order-15 score stream on the first
     run, and place the same three swamps. `MAPX_MONUMENT_SCORE` is what made that measurable: it
     records one row per candidate that cleared the distance minimums, carrying the distances, the
     score, the running best and the admission — so `GetDistanceInfo`, the sqrt round trip and the
     priority base are separately scoreable, where the 81 placements can only fail as a unit.

     Four deliberate breakages, to establish the stream can fail: dropping `Path.Monuments` scores
     0/118; skipping `ApplyTerrainAnchors` scores 1/118, diverging first on an `accepted` flip;
     writing the score as `round(s*2)` instead of `round(sqrt(s)²*2)` scores 75/118; and swapping
     the operands of `SqrDistance` moves candidate 0 by exactly **one ulp** — measured proof that
     `GJK.Distance2` is not bit-symmetric and that `placed.SqrDistance(candidate)` is load-bearing.

     **A fifth came back negative and matters more than the four.** Forcing `CheckPlacement` to
     return true unconditionally still scores 118/118: no jungle candidate that survives the
     anchors ever fails the topology-corner test, so that gate is ported but **untested**. Same
     shape as the anchors' zero-`Radius` caveat below — the first prefab whose corners can fail is
     what tests it, and a green run at order 15 must not be read as covering it.

     Two things the stream settled that no dump could. The folder loads **three** elements sharing
     one prefab id, which `monuments.json` collapses — 24 acceptances is 8 groups × 3 prefabs, and
     `Shuffle`'s draw count agrees. And `best` is 0 on every record, because
     `DistanceDifferentType == Any` breaks the loop on the first acceptance, so no prefab attempt
     ever scores against a previous winner.
   - **This list is now largely closed.** `ApplyTerrainFilters`/`Checks`, `GetDistanceInfo`,
     `Prefab.CheckEnvironmentVolumes` and the boat pathfinder (`PathFinder` +
     `TerrainPath.CreateBoatCostmap`, `worldgen/src/boatpath.rs`) are all ported; the whole stage
     runs in `chain` and the `.map`'s `Monument` prefabs are the port's own at 12345/1000. What
     remains is `ApplyWaterChecks` — unreachable, no prefab in the game carries a `WaterCheck` —
     `ApplyEnvironmentVolumeChecks` (the four `underwater_lab` prefabs only), and `CheckPlacement`'s
     water test, which reads a `WaterBody`'s `Collider.bounds` and needs the PhysX overlap.
     `CheckEnvironmentVolumes` reads `EnvironmentVolume` **components on the hierarchy** rather than
     `PrefabAttribute`s; the dump was extended for it. The boat pathfinder is reachable from only
     five prefabs in the whole corpus — the two harbors and the three fishing villages, eight
     connects between them — so it blocks two stage instances, not eighteen. Its priority queue is a sorted intrusive linked list whose
     head is never displaced once the list has two entries, so `Pop` returns the minimum as of one
     insertion ago rather than the true minimum; that quirk is part of the observable behaviour, and
     it cannot change *this* gate's answer, which only asks whether a route exists.

   Ground truth is the 81 `Monument` entries in `traces/4500-1337/prefabs.json`, with id, position,
   rotation and scale. `traces/4500-1337-ue/` holds the per-order draw and score streams, one input
   snapshot per order (including `placement.bin` and `landmarks.json`) and `monuments.json`; it has
   no `prefabs.json` of its own, because a monument capture is killed before the world dump.

   **The first target is smaller than it looks.** `ue_jungle_swamp_a` (id 195135006, priority 3,
   bounds 120×40×120) is the only prefab in `unique_environment/jungle` that reaches the attempt
   loop. Of the nine rule arrays it carries only three — `terrainAnchors` (22 of them),
   `terrainPlacements`, `decorComponents` (one `DecorRotate`, ±180° on Y) — and no terrain filters,
   terrain checks, water checks, environment-volume checks or path connects. So the gates that have
   to be ported for this instance are `ApplyTerrainAnchors`, `ApplyDecorComponents` and
   `CheckPlacement`, and the boat pathfinder is not on the path at all.

   **The draw stream is a complete oracle for everything up to the scoring gates.** Nothing after
   the decor components draws — `GetDistanceInfo`, the terrain gates and `CheckPlacement` are all
   deterministic — so the whole stream is predictable from the candidate generator, the
   `SpawnFilter`, `GetHeight` and the decor components alone, with no GJK and no OBB.
   `worldgen-lab replay --trace ... --order 15` does exactly that: **16,248 / 16,248 draws exact**
   across 5,130 attempts. One command validates five ported pieces at once.

   `ApplyTerrainAnchors` draws nothing, so the stream cannot see it. Its output is `pos.y`, and the
   world dump records that — and `x`/`z` are final before the anchors run, so each placed monument
   matches back to its candidate on those two alone. All three placed swamps come out bit-exact.
   Caveat on how much that proves: all 22 anchors have `Radius`, `Offset` and `SlopeScale` of zero,
   so the neighbourhood scan and the slope term are ported but **untested** — the first prefab with
   a non-zero `Radius` is the real test of those two branches.

   One correction to an earlier reading: the folder does not load exactly one prefab. `Shuffle`
   advances the seed six times before the first recorded draw, which is 2×3 — three elements. The
   other two never reach the attempt loop (they contribute no draws and no placements), and
   `monuments.json` lists only one because the dump dedupes by prefab ID. `replay` solves the count
   from the stream's first pre-state rather than trusting the dump, and prints the disagreement.

   **Capturing this cheaply matters.** A naive dump makes the run unusable: walking a rule attribute
   at depth 3 follows its `prefabAttribute` back-reference into the whole library, and
   `PrefabAttribute.Library.FindAll(id)` costs an attribute warmup of roughly two seconds *per
   prefab*. Doing that for all 82 took the Mountains stage from 1.8 ms to over three minutes.
   `MAPX_MONUMENT_FOLDER` now scopes the rule capture to the folder under study, `RuleDepth` is 2,
   and the dump is flushed per stage — so the run can be killed as soon as the target stage is past
   rather than grinding through cliffs and decor. Order 15 lands about ninety seconds in, before
   erosion. See docs/spec/NATIVE-READING.md for the full list of probe traps.
5. **Terrain carving/topology from paths** — `Generate{River,Road,Rail}Terrain`/`Topology`/
   `Texture`. Deterministic given step 3's splines.
6. **Cliffs and decor last** — `PlaceCliffsUniform` alone is 92.1 s / 33.6% of generation and
   31 181 of 33 873 prefabs are `Decor`. Highest cost, lowest value for a seed-search product,
   and entirely downstream. Defer.

Cost profile at 4500 (274.4 s total) for planning: `PlaceCliffsUniform` 33.6%, `GenerateErosion`
23.8%, `PlaceMonuments` 6.7%, `PlaceDecorUniform` 6.2%, `GenerateRailLayout` 3.6%,
`PlaceCliffs` 3.3%, `GenerateRailTerrain` 3.2%, `GenerateRiverLayout` 2.7%.

## 7. Known gaps

- **`unhandled.txt`** lists 10 types the walker stubbed, all reached only via the deliberately
  shallow `spawnTimings` walk: `TerrainAnchor[]`, `TerrainCheck[]`, `TerrainFilter[]`,
  `TerrainModifier[]`, `TerrainPlacement[]`, `WaterCheck[]`, `DecorComponent[]`,
  `EnvironmentVolumeCheck[]`, `GameManager`, `PrefabAttribute+Library`. The first six are
  per-prefab placement rules ("does this monument fit here"); `MonumentDump` now captures them
  from the attribute library, and `terrainAnchors` and `decorComponents` are read by the port.
  No stage field dump hit a stub or the node budget.
- **`TargetCount 0` semantics** — resolved: `num3 = RoundToInt(TargetCount * multiplier)` gates the
  prefab loop with `if (num3 > 0 && a.Count >= num3) break`, so zero means unbounded rather than
  none. `Mathf.RoundToInt` is `(int)Math.Round(f)` — banker's rounding, so a `TargetCount` of 5
  against a 0.5 multiplier would give 2, not 3. None of the 18 stages hits a tie today.
- **Salt** — only ever observed as `1`. Its effect on generation is untested.
- **`GenerateErosion` statics** include a `splatPaintingData` struct that reads as uninitialised
  (`IsValid: false`, garbage floats) *at dump time*. It is not generation input — but it is
  generation **output**: `GridErosion` fills it with the height delta and angle maps, and a later
  splat stage consumes it. `worldgen`'s erosion computes the delta and drops it; wire it up when
  that stage is ported.
- **`AngleMap`** is allocated `UninitializedMemory` and its edge rows are never written, yet
  `ErosionAndDepositionJob` reads them. It only survives because border velocity is forced to zero,
  so the garbage is multiplied out. If Facepunch ever changes that multiply, real generation
  becomes nondeterministic.
- The stage list is scene data and can be **reordered by a Facepunch update** without any code
  change. Re-run the probe every force wipe; `stages.json` diffing is the churn detector.

## 8. Reproducing a trace

`scripts/capture/probe-run.ps1` is the way in — it picks the environment, parks the Talos mods, generates a
fresh identity, waits on the right artefact, collects, and audits what it captured. It has four
profiles, one per kind of question:

| profile | switch | what it answers |
|---|---|---|
| world | *(default)* | the base layers, erosion, rivers, and the two samplers |
| monument | `-MonumentFolders … -MonumentOrders …` | one `PlaceMonuments` instance: draws, scores, snapshots. Stops after the last order |
| GJK oracle | `-GjkInput <gjk-in.bin>` | the designed OBB pairs. Killed within seconds; writes `gjk-in.sha256` to bind answers to questions |
| asset survey | `-MonumentSurvey` | every monument prefab in every folder **with its rule arrays** — which prefab carries a `TerrainFilter`. Slow (an attribute warmup per prefab), so run it at size 1000 |

```
pwsh -File scripts/capture/probe-run.ps1 -Seed 1337 -Size 4500 -Verify
```

The manual sequence below is the fallback when a run needs an environment no profile covers:

```
cd rust-seed-reversal
task probe:deploy                      # builds + copies MapExplorer.WorldProbe.dll
# move HarmonyMods/Talos.*.dll aside first — they add boot noise and dial a dead socket
RustDedicated.exe -batchmode -nographics -logfile mapx.log \
  +server.identity <FRESH-IDENTITY> +server.seed <SEED> +server.worldsize <SIZE>
task probe:collect -- <SIZE>-<SEED>    # copies HarmonyMods/mapx-trace/<run> into traces/
```

The identity **must** be fresh or its cached `.map` makes `WorldSetup` skip generation entirely
and the trace comes out empty (`ProceduralComponent.RunOnCache` exists for exactly this path).

### Per-stage snapshots

`layers/*.bin` is the final map and validates only the last stage that touched it. To get ground
truth for a specific stage, set `MAPX_SNAPSHOT` before launching:

```
$env:MAPX_SNAPSHOT = "GenerateHeight,GenerateBiome,GenerateTopology,GenerateSplat"   # or "*"
```

The probe then writes `snapshots/<order>-<StageClass>/{height,biome,topology,splat,water,alpha}.bin`
after each named stage, plus `terrain.json` (`TerrainMeta.Position`/`Size`, both axis angles, ocean
level, and every map resolution — none of which is in the `.map` file). `*` at size 4500 would
write ~90 × 105 MB, hence the opt-in.

### Per-iteration snapshots (`GenerateErosion`)

A stage-level snapshot only says *whether* a 512-iteration feedback loop ended up wrong. `MAPX_EROSION_TRACE`
says *when* and *which array*, which is the difference between bisecting and guessing:

```
$env:MAPX_EROSION_TRACE = "hash"          # 512 rows of six FNV-1a hashes: height water sediment
                                          # velocity flux angle
$env:MAPX_EROSION_TRACE = "hash,dump=70"  # plus the full height/water/angle/flux arrays at iter 70
```

```
worldgen-lab erosion --size 1000 --input <snapshots> --iter-truth <run>/erosion/iterations.txt
worldgen-lab erosion ... --dump-iters 70 --iter-dumps <run>/erosion    # cell-level, once an iteration
                                                                   # is named
```

`worldgen acos`: removed 2026-10-01 (settled; last at commit d23afc2).

### Path lists, normals, and the Slerp oracle (layout stages)

`paths.json` at the top of a trace is the **final** set and cannot say which stage produced a path.
`MAPX_SNAPSHOT` now also writes `paths.bin`/`paths.json` beside the layers, per stage: nodes then
tangents as raw float32, so a diff is bit-exact rather than JSON round-trip-exact.

Two more oracles existed for the same reason `worldgen acos` did — the function is not in any
shippable source:

```
$env:MAPX_NORMAL_TRACE = "2000000"   # (worldPos -> normal) from TerrainHeightMap.GetNormal,
                                     # while MAPX_NORMAL_STAGE (default GenerateRiverLayout) runs
$env:MAPX_SLERP_TRACE = "<slerp-in.bin>"   # answers arbitrary Vector3.Slerp triples in-game
$env:MAPX_GJK_TRACE   = "<gjk-in.bin>"     # answers arbitrary OBB.SqrDistance(OBB) pairs in-game
```

### The score stream (`PlaceMonuments` gates)

```
$env:MAPX_MONUMENT_SCORE  = "400000"                  # per-candidate score records, capped
$env:MAPX_MONUMENT_TRACE  = "400000"                  # the draw stream, same scoping
$env:MAPX_MONUMENT_FOLDER = "unique_environment/canyon,unique_environment/jungle"   # comma-separated
$env:MAPX_SNAPSHOT        = "PlaceMonuments@13,PlaceMonuments@15"  # layers + landmarks.json at entry

worldgen-lab replay --seed 1337 --size 4500 --trace <run> --order 15 --truth <run>/prefabs.json
```

`scripts/capture/probe-run.ps1 -MonumentFolders ... -MonumentOrders 13,15,17,19` wires all of that up. One
run covers many stages; each writes `monument-{draws,scores}-<order>.bin`.

72 bytes per record: `prefabId`, `k`, the post-decor position, **rotation and scale**, the three
`DistanceInfo` minimums, the score, the running best, and whether the candidate was admitted. One
row per candidate that cleared the distance minimums — the filter roll and the minimums themselves
emit nothing. (Captures predating the transform fields are 44 bytes and still readable, minus the
rot/scale check.)

Rotation and scale are recorded because they are the only outputs of `ApplyDecorComponents` that
nothing else observes, and a 1-ulp error in either surfaces downstream as a 1-ulp distance with no
way to attribute it. That is exactly what happened: see PLACEMENT-SPEC §0 on `EulerToQuaternion`.

The hook is a Harmony **transpiler** on `Process` with semantic anchors, like `ErosionTrace`: it
finds the `GetDistanceInfo` store, the `RoundToInt`-then-`sub`/`add` store that writes `num9`, and
the `num7 = num9` admission, and warns and runs unpatched rather than corrupting the stage if any
of them moves. Its injections sit between existing loads so no instruction moves and no branch
label is rewritten.

Kill the capture on the **order-15 line in `stages.jsonl`**, not on the post-stage snapshot
directory: the stage record lags the score flush by one stage, and waiting on the directory ends
the run one flush early, leaving a trace whose stage fields cannot be read.

```
worldgen-lab normals --size N --input <snapshots> --truth <run>/normals.bin      # score get_normal
```

`worldgen-lab normals --out/--iter-truth`: removed 2026-10-01 (settled; last at commit d23afc2).

The Slerp oracle is the more general trick: rather than guess at native code, write the exact
inputs a port needs answered and have the game evaluate them. It needs only a live runtime, so it
runs at the first stage of any world — a size-1000 run answers questions generated from a 4500 map.
It is what proved the corner normals exact and localised the remaining error to `Slerp` itself.

Its stronger form is to **design** the inputs rather than record them. A recorded triple exercises
the whole function at once, so a miss cannot be attributed to a step and scoring plateaus — it sat
at 45% for a long time. `worldgen slerp --out` instead emits groups whose geometry makes chosen
steps provably exact (an axis that normalises to exactly `(0,0,1)`; a `from` of magnitude exactly
1), so each group has one suspect:

`worldgen slerp`: removed 2026-10-01 (settled; last at commit d23afc2).

That is what established that Unity's `Vector3.Slerp` is the **orthonormal-basis** form, not the
quaternion form the C++ appears to use: no displacement of the half-angle `cos`, out to 64 ulps,
could reach the recorded answers, which no rounding difference explains — the expression has to
contain `cos` of the whole angle. It also showed the second basis vector comes from
`Cross(axis, u)` rather than by projecting `u` out of `to` (the subtraction loses everything as the
inputs approach parallel), and that Unity's C++ `Lerp` is `b*t + a*(1-t)` where its C# `Mathf.Lerp`
is `a + (b-a)*t`, which makes the nearly-parallel early-out exact.

### The GJK oracle (`OBB.SqrDistance`)

The same trick again, for the Burst `GJK.Distance2` behind `OBB.SqrDistance`:

```
worldgen-lab gjk --out gjk-in.bin                          # 120 000 designed pairs, no world needed
$env:MAPX_GJK_TRACE = "<abs path>\gjk-in.bin"          # answered at the first stage of any world
worldgen-lab gjk --input gjk-in.bin --truth <run>/gjk-out.bin
```

A record is 32 float32: two boxes of `(position, scale, rotation xyzw, bounds.center,
bounds.extents)` — the four constructor arguments rather than a reconstructed OBB, so port and
game build the box from identical inputs and the constructor is under test too. Six groups, each
leaving one suspect: `axis` and `ties` are even integers so the arithmetic is exact and a miss is
structural (corner order, the support tie rule, the reduction picking a different feature);
`rotated` adds dirty arithmetic; `grazing` puts centimetres between 100 m boxes at world
coordinates, which is where the `1e-8` termination test and the tetrahedron's `-1e-5` enclosure
test are both live; `overlap` must return the literal `0` through the enclosure path; `monument`
is the regime real callers land in. Scoring reports, per group, how many misses sit within one
ulp, how many disagree only about whether the answer is zero, and the iteration-count histogram —
a miss whose walk differs from its neighbours' is a flipped branch, not rounding.

`traces/286-12345-1000/gjk-out.bin` is the committed fixture and `verify.ps1` scores against it.
Only the answers are committed: the pairs are a deterministic xorshift, so `worldgen-lab gjk --out`
reproduces the 15 MB input exactly and the script regenerates it. The hook answers at the first
stage of any world, so re-capturing after a wipe costs one size-1000 boot, not a full generation.

Two cautions the harness earned. A designed group whose inputs fall inside the
`dot > 1 - kEpsilon` early-out scores 100% while testing nothing — filter onto the branch under
test. And a per-step blame table is meaningless if the winning model routes around the probe
points; pin the model with `--slerp` when reading one.

`ErosionTrace` is a Harmony **transpiler** on `GridErosion`, injecting a checkpoint at the end of
each loop iteration. Both its anchors are semantic, not positional, so it survives the stage being
recompiled: the arrays are whichever locals are stored into the named job fields
(`PrepareMapJob.HeightMapAsFloat`, `RefillOceanJob.WaterMap`, …), and the end of an iteration is the
`dependsOn` store after the last job scheduled in the body (`EvaporationJob`). If an anchor moves it
warns and runs unpatched rather than corrupting the run.

The loop schedules all 512 iterations without completing any, so a checkpoint has to `Complete()`
mid-loop. That forces execution earlier than the game would but changes no arithmetic — the handles
are one linear dependency chain. (It would also mask a genuine race, which is worth remembering if
a divergence ever fails to reproduce.)

Why this is worth its keep beyond the current bug: after a force wipe, `--iter-truth` against a
fresh trace names the first iteration and array that changed, and `--quirks no-<name>` re-tests each
measured Burst codegen assumption individually.

Run against a target-build capture's snapshots (the 286 fixture this section used is deleted):

```
task lab -- layers --seed 12345 --size 1000 --truth ../traces/<buildid>-1000-12345/snapshots
```
