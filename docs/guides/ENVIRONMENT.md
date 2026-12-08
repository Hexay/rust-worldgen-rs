# Environment variables

What `worldgen` and `worldgen-lab` read from the environment. Paths are relative to the repo root.

The library reads no environment variable at run time. Both binaries build
`runtime::inputs::{Inputs, Switches, Debug}` in `worldgen/src/cli/env.rs` and stages read them
through `StageCtx::{inputs, switches, debug}`. "Read at" is the `env.rs` line; the consuming site is
named in the effect column.

Read spelling (from `env.rs:20-34`):

- **path / string** rows read with `env::var`: unset *or non-UTF-8* is absent.
- **os-path** rows read with `env::var_os`: any value, including empty, is taken.
- **flag** rows test presence with `env::var_os`: any value turns them on, including `0` and the
  empty string. Unset is the only "off".

`scripts/bake/bake-env.sh` (sourced, not run) exports `MAPX_TRACES` and the eight bake variables it
lists; a pre-set variable wins.

## Build time

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_TRACES` | Presence sets `cfg(traces)`, which un-ignores the corpus tests. | any value (presence) | `worldgen/build.rs:43` (table at `:12`) | those tests report *ignored* |
| `MAPX_HEIGHT_MAPS`, `MAPX_PATH_MESHES`, `MAPX_FOOTPRINTS`, `MAPX_ENV_VOLUMES`, `MAPX_DUNGEON_PARTS`, `MAPX_PATH_CONNECTS` | **All six** present sets `cfg(bakes)`, which un-ignores the real-bake tests. | any value (presence) | `worldgen/build.rs:43` | those tests report *ignored* |
| `MAPX_PROCOBJ_REPLAY` | Presence sets `cfg(procobj_replay)`. | any value (presence) | `worldgen/build.rs:43` | those tests report *ignored* |
| `MAPX_PROCOBJ_WATER_CAPTURE` | Presence sets `cfg(procobj_water)`. | any value (presence) | `worldgen/build.rs:43` | those tests report *ignored* |
| `PHYSX_SRC` | Include and source root for compiling `physx/convex.cpp` and PhysX's cooking sources. Read only under `--features physx`. | checkout of NVIDIAGameWorks/PhysX 4.1 | `worldgen/build.rs:53` | build panics under `--features physx`; not read otherwise |
| `MAPX_SRC_DIR` | **Output, not input.** `build.rs:34` emits it as `<CARGO_MANIFEST_DIR>/src`; `oracle/freshness.rs:22` reads it with `env!` to warn when a source file is newer than the running binary. Setting it in the shell has no effect. | — | `worldgen/src/oracle/freshness.rs:22` | — |

Cargo reruns the build script when any of the test-input variables or `PHYSX_SRC` changes. The
`cfg`s are decided at build time and the values are read again at test run time — see
[Tests](#tests). A variable set for the build and unset (or pointing nowhere) for the run fails the
test; it does not skip it.

## Server install

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `RUST_SERVER_DIR` | Root of the dedicated-server install. Supplies the default `RustNative.dll` (`<dir>/RustDedicated_Data/Plugins/x86_64/RustNative.dll`, overridden by `--dll`) and the default `MAPX_MONUMENTS_BUNDLE`. | directory | `worldgen/src/cli/env.rs` | the target build's install ([TARGET-BUILD](../status/TARGET-BUILD.md)) |

The default comes from `port-build.env` at the repo root, the one place the target build is pinned;
`scripts/paths.{sh,ps1}`, the Taskfile and `env.rs` read it rather than repeating it.

## Artefacts — `generate` without `--schedule`

Read only by `generate` (and `doctor`) when no `--schedule` is given; see
[QUICKSTART](QUICKSTART.md). Each fills only what the flags and the variables above left unset.

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_BUILD` | Which `<build>/` the artefacts and bakes are taken from. Differing from the install's buildid is reported as a vintage cross, not refused. | steam buildid | `cli/artefacts.rs` `fill` | `"buildid"` of `<RUST_SERVER_DIR>/steamapps/appmanifest_258550.acf` |
| `MAPX_ARTEFACTS` | Root holding `<build>/{schedule,rules,manifest.json}` (`task artefacts`). | directory | `cli/artefacts.rs` `artefacts_root` | `<checkout>/artefacts` |
| `MAPX_BAKES` | Root holding `<build>/` bakes (`task bake`); each file fills the matching `MAPX_*` bake variable that is unset. | directory | `cli/artefacts.rs` `bakes_root` | `<checkout>/bakes` |

`generate --custom` also reads `MAPX_CUSTOM_PREFABS`: the directory `customPrefab.id` resolves in,
as `<dir>/<id>.map` (`cli/env.rs`, `custom::adapt::custom_prefab`). Unset, every `customPrefab` is
refused as unsupported. See [CUSTOM-GENERATOR](CUSTOM-GENERATOR.md).

## Bakes

Artefacts of `tools/prefabbake` and `tools/placementbake`. Each is held as a path and opened only by
the stage that needs it. "Refuses" means the stage returns an error naming the variable.

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_HEIGHT_MAPS` | `AddToHeightMap` / `AddToAlphaMap` prefab library for `ProcessProceduralObjects`. Height half: `stages/proc_objects/halves.rs:16`. Derived alpha objects: `stages/proc_objects/alpha.rs:112`. | path, `height_maps.json` | `env.rs:56` | height half refuses (the water half still runs the river chunks); alpha half refuses only when the trace has no `procobj-alpha.bin` |
| `MAPX_PATH_MESHES` | Template meshes for `GenerateRiverMeshes` (`stages/river/meshes.rs:49`) and the road-style mesh stages (`stages/road/meshes.rs:81`). | path, `path_meshes.json` | `env.rs:57` | refuses, unless the stage has nothing to build (no rivers / no eligible paths) |
| `MAPX_DUNGEON_PARTS` | Dungeon parts library, opened together with `MAPX_PATH_CONNECTS` at `stagekit/dungeon/bake/read.rs:145`. | path, `dungeon_parts.json` | `env.rs:58` | refuses wherever `dungeon::bake::open` is called |
| `MAPX_PATH_CONNECTS` | Path-connect library, second half of the same open (`read.rs:150`). | path, `path_connects.json` | `env.rs:59` | as above |
| `MAPX_DUNGEON_BASE` | Library `GenerateDungeonBase` derives its run from when there is no `dungeon.json` (`stages/dungeon_base/bake.rs:270`). | path, `dungeon_base.json` | `env.rs:60` | `derive_run` refuses |
| `MAPX_ENV_VOLUMES` | Per-prefab `EnvironmentVolume` library; the scene set is rebuilt from it and the run's own spawns when no capture of the world carries `env_volumes.json` (`stagekit/placer/derived_scene.rs:24`). | path, `env_volumes.json` | `env.rs:61` | the derived scene refuses |
| `MAPX_FOOTPRINTS` | Per-prefab `TerrainFootprint` library for the placers (`stagekit/placer.rs:95` → `prefab/terrainfootprint/bake.rs:106`). | path, `footprints.json` | `env.rs:62` | refuses |
| `MAPX_PLACEMENTS` | The `TerrainPlacement` texture bake, used as given (`prefab/terrainplacement/bake.rs:82`). Asked for by `monument_terrain/output.rs:36`, `dungeon_grid/inputs.rs:26` and `pathobjects/library.rs:80`, and only when a placed prefab needs a baked texture. | os-path, `placements.bin` | `env.rs:63` | falls back to the path keyed on `MAPX_MONUMENTS_BUNDLE` |
| `MAPX_MONUMENTS_BUNDLE` | Used only when `MAPX_PLACEMENTS` is unset: the bundle whose path (lowercased), length and mtime key `<temp>/mapx-placements-<hash>.bin` (`formats/bake/placements.rs:169`). The bundle is stat'ed, not opened. | os-path, `monuments.bundle` | `env.rs:65` | `<RUST_SERVER_DIR>/Bundles/shared/monuments.bundle` |

A bake path that resolves but does not exist is a refusal too ("no bake at …"), not a silent skip.

## Rules

Where rule dumps come from when the trace being run does not hold them. `--rules TRACEDIR` is the
flag counterpart (`Rules.trace`): under `generate` it places the work directory beside that trace so
the sibling search finds it (`pipeline/genesis.rs:59`).

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_RULES_TRACE` | Pins the monument rules: tried before the trace's own `monuments.json` and its siblings (`stagekit/monument/rules.rs:216`). For `decor.json` it is tried after the trace's own file and before the siblings (`stagekit/placer/rules.rs:44`). A file value is used as given for `monuments.json`; its parent directory is used for `decor.json`. | os-path: a trace directory, or a `monuments.json` | `env.rs:71` | trace's own file, then sibling traces — same procgen first, then alphabetical |
| `MAPX_ASSET_RULES` | First candidate in the `assetrules.json` merge (`prefab/assetrules/load.rs:150`); candidates are merged first-wins, not chosen between. Under `generate` it also starts the off-thread prefetch (`pipeline/prefetch.rs:27`). | path: an `assetrules.json`, or a directory holding one | `env.rs:72` | trace's own file, then every sibling's |
| `MAPX_MONUMENTS` | `monuments.json` the rail stages read monument rail connectors from (`stages/rail/common.rs:149`). Consulted only when the stage input has a `landmarks.json` — never under `generate`. | path, `monuments.json` | `env.rs:73` | `<trace root>/monuments.json`; the stage refuses if that is missing |

## Switches — change computed output

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_WTL_EXACT` | **Changes results.** Replaces the transcribed native 4x4 inverse with the f64 reference (`Matrix4x4::inverse_wide`) for every `TerrainPlacement` world-to-local matrix (`prefab/terrainplacement/apply.rs:45`, via `Maps.exact_inverse`, `maps.rs:69`). A diagnostic: output produced with it set is not the port's answer. | flag | `env.rs:81` | native-transcribed inverse |

`MAPX_WTL_EXACT` is the only variable in this class. Because it is a presence flag,
`MAPX_WTL_EXACT=0` turns it **on**. Do not leave it exported in a shell used for `chain`, `verify`,
`golden` or `mapcheck`.

## Switches — speed only

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_EROSION` | `gpu` runs erosion's 512 iterations on CUDA; output is bit-identical (docs/perf/PERF-EROSION.md §19). Needs a `--features gpu-cuda` build, else it warns and runs on the CPU. Also the default of `worldgen-lab --erosion`. | `cpu` or `gpu`; anything else panics | `stages/erosion.rs` (`Backend::from_env`) | CPU |

## Debug probes and dumps

None of these is meant to change a layer. Two change execution rather than output and are marked.

| variable | effect | value | read at | unset |
|---|---|---|---|---|
| `MAPX_ROADSIDE_PROBE` | Any value: `PlaceMonumentsRoadside` prints a per-round line and the gate funnel (`stagekit/monument/roadside/select.rs:124`). The value is also parsed as points; for each, the distance to the nearest generated candidate is printed, with candidate counts per slot and road (`stages/monument_terrain/roadside.rs:116`). | `x,z;x,z` world coordinates (unparseable entries are skipped) | `env.rs:89` | off |
| `MAPX_ROADSIDE_STREAM` | Writes one record per roadside candidate scored, in call order, for `scripts/capture/roadside_diff.py` (`stagekit/monument/roadside/stream.rs:16`). Panics if the file cannot be created. | os-path, output file | `env.rs:90` | off |
| `MAPX_SPAWN_BLAME` | `worldgen-lab stage`: `spawndump::diff` prints every differing spawn, not only the first per kind (`lab/stage.rs:231`, `oracle/spawndump.rs:130`). | flag | `env.rs:91` | first difference per kind |
| `MAPX_DECOR_ROADSIDE_PROBE` | Prints a `PLACED x y z` line per roadside decor placement (`stages/decor/roadside.rs:217`). | flag | `env.rs:92` | off |
| `MAPX_DUNGEON_FROMTO` | Writes one line per `GenerateDungeonBase` segment with the bit patterns of its `FromToRotation` operands (`stages/dungeon_base/stage.rs:228`). | path, output file | `env.rs:93` | off |
| `MAPX_STAGE_DUMP` | `monument_terrain` writes `height.bin`, `splat.bin`, `topology.bin` into the directory, plus `heighttrace.bin` / `modtrace.bin` when `MAPX_HEIGHT_TRACE` is set (`stages/monument_terrain/output.rs:59`). Overwritten by each monument stage that runs. | os-path, directory (created) | `env.rs:94` | off |
| `MAPX_PLACED_DUMP` | At the stage whose order equals the value, prints the monument selection's inputs: `PLACED_M`, `PLACED_E`, `PLACED_SCENE` (`stages/monument_terrain/select.rs:120`). | string, a stage order number | `env.rs:95` | off |
| `MAPX_POWER_ENDPOINTS` | `GeneratePowerlineLayout` prints an `ENDPOINT` line per power endpoint (`stages/powerline_layout.rs:65`). | flag | `env.rs:96` | off |
| `MAPX_PROCOBJ_DUMP` | `ProcessProceduralObjects` writes `procobj-height.bin`, `procobj-water.bin` (`stages/proc_objects/halves.rs:75`), `procobj-objects.bin` and `procobj-water-objects.bin` (`replay.rs:93`) into the directory, and prints a `PROCOBJ_BOX` line per object (`height.rs:91`). | os-path, existing directory | `env.rs:97` | off |
| `MAPX_PROCOBJ_ALPHA` | A captured `procobj-alpha.bin` to score the derived `AddToAlphaMap` objects against when the trace has none. Scored only, never used as the source (`stages/proc_objects/alpha.rs:178`). | path, `procobj-alpha.bin` | `env.rs:98` | no cross-check |
| `MAPX_HEIGHT_WATCH` | Height-map cells the procedural-object height half narrates per object (`stages/proc_objects/height.rs:90`, `height/cast.rs`). **Execution:** when non-empty the half casts object by object instead of batching (`height.rs:183`), and a watched cell is cast even where the triangle grid is empty. | `row,col;row,col` (row = z index) | `env.rs:99` | off |
| `MAPX_WATER_WATCH` | The same for the water half: a `WATER_WATCH` line per watched cell (`stages/proc_objects/water.rs:208`). | `row,col;row,col` | `env.rs:100` | off |
| `MAPX_RAIL_PROBE` | `GenerateRailLayout` prints a `rail probe:` line per connect attempt and outcome (`stages/rail/layout.rs:49`). | flag | `env.rs:101` | off |
| `MAPX_HEIGHT_TRACE` | Records every monument `TerrainPlacement` height write (`prefab/terrainplacement/maps.rs:68`) and every `TerrainModifier` height write (`pipeline.rs:29`, process-wide). Written to disk only when `MAPX_STAGE_DUMP` is also set. **Execution:** the monument height stamp runs serially while it is on (`prefab/terrainplacement/monument.rs:51`). | flag | `env.rs:102` | off |
| `MAPX_BOUNDARY_DUMP` | `generate` writes the walk's layers and a `prefabs.tsv` after each stage listed in `MAPX_BOUNDARY_ORDERS`, as `<order:03>-<Class>/` in the probe's snapshot layout (`cli/generate/dump.rs`). Used by `task media:gif`. | os-path, directory (created) | `env.rs` (`boundary_dump`) | off |
| `MAPX_BOUNDARY_ORDERS` | The stage orders `MAPX_BOUNDARY_DUMP` writes; required with it, since every stage is ~90 MB at size 3000. | comma-separated orders | `env.rs` (`boundary_dump`) | nothing dumped |
| `MAPX_NO_DEFLATE_CACHE` | Disables reading and writing `<temp>/mapx-deflate/` (`pipeline.rs:28` → `formats/json/deflate.rs:120`). Set it while hand-editing a dump: the cache is validated on length and mtime, not content. | flag | `env.rs:103` | cache on |

`MAPX_HEIGHT_TRACE` and `MAPX_PROCOBJ_ALPHA` share their names with unrelated probe-side variables
— see [Probe side](#probe-side).

## Tests

Read by test code at test run time. Each test is `ignore`d unless its `cfg` was set at build time
(see [Build time](#build-time)); once compiled in, a missing input fails rather than skips.
`testkit::input(var)` (`worldgen/src/testkit.rs:14`) panics when `var` is unset and asserts the path
exists.

| variable | effect | value | read at | unset at run time |
|---|---|---|---|---|
| `MAPX_TRACES` | Root of the trace corpus; `testkit::trace(name)` asserts `<root>/<name>` exists. | directory | `worldgen/src/testkit.rs:21` | panics |
| `MAPX_PROCOBJ_REPLAY` | Directory holding a `procobj-objects.bin` written by `MAPX_PROCOBJ_DUMP`: fixture for the height-half replay tests, and the "ours" side of the water object comparison. | directory | `stages/proc_objects/replay/tests.rs:107`, `water/capture_tests.rs:221` | panics |
| `MAPX_PROCOBJ_WATER_CAPTURE` | A trace directory holding the probe's water capture, for the water capture tests. | directory | `stages/proc_objects/water/capture_tests.rs:39`, `:91`, `:221` | panics |
| `MAPX_HEIGHT_MAPS` | Real-bake check of the library. Separately, an optional extra assertion inside a water capture test. | path | `formats/bake/height_maps/tests.rs:134`; optional at `stages/proc_objects/water/capture_tests.rs:122` | panics; the optional assertion is skipped |
| `MAPX_PATH_MESHES` | Real-bake check. | path | `formats/bake/path_meshes/tests.rs:87` | panics |
| `MAPX_FOOTPRINTS` | Real-bake checks. | path | `prefab/terrainfootprint/bake/tests.rs:6`, `:36` | panics |
| `MAPX_DUNGEON_PARTS`, `MAPX_PATH_CONNECTS` | Real-bake checks, opened together. | paths | `stagekit/dungeon/bake/tests.rs:28` | panics |
| `MAPX_ENV_VOLUMES` | Real-bake checks against a trace's `env_volumes.json`. | path | `prefab/envvolume/bake/tests.rs:53`, `:92` | `:53` (gated on `traces` only) falls back to `<MAPX_TRACES>/../bakes/25675327/env_volumes.json`; `:92` panics |

## Temp-directory caches

Written under `std::env::temp_dir()` by library code. None is cleaned up.

| path | written by | key | disabled by |
|---|---|---|---|
| `mapx-placements-<hash>.bin` | `tools/placementbake` writes it; the library only computes the path (`formats/bake/placements.rs:169`) and reads it | bundle path (lowercased), length, mtime seconds | bypassed by `MAPX_PLACEMENTS`, which names a bake outright |
| `mapx-deflate/<hash>.txt`, `.layout` | `formats/json/deflate.rs:119` (`deflated_file`); the `.layout` sidecar from `stagekit/monument/rules/records.rs:78` | source path + skip list; validated against the source's length and mtime | `MAPX_NO_DEFLATE_CACHE` |
| `mapx-erosion-<size>-<hash>.bin` | `stages/erosion_splat/products.rs:70`, only when the trace has a `GenerateErosion-in` snapshot (never under `generate`) | size + FNV of the input height and topology | nothing |
| `worldgen-rule-slices/<tag>-<hash>.{json,key}` | `stagekit/placer/slice/store.rs:6` | canonical source path, length, mtime nanoseconds, needle — compared in full from the `.key` file | nothing |

`generate` without `--rules` also creates its work directory there: `mapx-generate-<size>-<seed>/`
(`pipeline/genesis.rs:63`).

## Probe side

Read by the C# capture probe inside the game server, not by the crate. `scripts/capture/probe-run.ps1`
sets them per capture profile. What each captures: [PROBE-RUNBOOK](PROBE-RUNBOOK.md). Only the read
site and the enabling value, as parsed there, are given here.

| variable | read at | enabled by |
|---|---|---|
| `MAPX_SNAPSHOT` | `probe/Snapshots.cs:31` | non-empty; `*` is every stage |
| `MAPX_SNAPSHOT_FULL` | `probe/Snapshots.cs:28` | exactly `1` |
| `MAPX_SNAPSHOT_DEDUP` | `probe/Snapshots.cs:29` | exactly `1` |
| `MAPX_RUN_NAME` | `probe/Trace.cs:58` | non-empty |
| `MAPX_MONUMENT_DUMP` | `probe/MonumentDump.cs:51` | non-empty and not `0` |
| `MAPX_MONUMENT_FOLDER` | `probe/MonumentDump.cs:72`, `MonumentScoreTrace.cs:55`, `MonumentTrace.cs:35` | folder list |
| `MAPX_MONUMENT_RULES` | `probe/MonumentDump.cs:79` | on unless `0`; `0` drops the rule arrays |
| `MAPX_MONUMENT_SCORE` | `probe/MonumentScoreTrace.cs:51` | positive integer |
| `MAPX_MONUMENT_TRACE` | `probe/MonumentTrace.cs:31` | positive integer |
| `MAPX_DECOR_DUMP` | `probe/DecorDump.cs:53` | non-empty and not `0` |
| `MAPX_DECOR_FOLDER` | `probe/DecorDump.cs:57` | folder list |
| `MAPX_DUNGEON_DUMP` | `probe/DungeonDump.cs:51` | non-empty and not `0` |
| `MAPX_ENV_VOLUME_DUMP` | `probe/EnvironmentVolumeDump.cs:80` | non-empty and not `0` |
| `MAPX_PLACER_COUNTERS` | `probe/PlacerCounters.cs:63` | non-empty and not `0` |
| `MAPX_PLACEMENT_MATRIX` | `probe/PlacementMatrixDump.cs:70` | `*`, or a term list; not `0` |
| `MAPX_EROSION_TRACE` | `probe/ErosionTrace.cs:38` | comma list of tokens, e.g. `hash` |
| `MAPX_HEIGHT_STAGE` | `probe/HeightTrace.cs:34` | stage name; default `GenerateRiverLayout` |
| `MAPX_NORMAL_TRACE` | `probe/NormalTrace.cs:29` | positive integer |
| `MAPX_NORMAL_STAGE` | `probe/NormalTrace.cs:33` | stage name; default `GenerateRiverLayout` |
| `MAPX_CLIFF_CHAIN_TRACE` | `probe/CliffChainTrace.cs:61` | positive integer |
| `MAPX_ROADSIDE_TRACE` | `probe/RoadsideTrace.cs:39` | positive integer |
| `MAPX_COSTMAP_TRACE` | `probe/CostmapTrace.cs:20` | exactly `1` |
| `MAPX_SPAWN_ROTATION` | `probe/SpawnRotationTrace.cs:37` | exactly `1` |
| `MAPX_PROCOBJ_TRACE` | `probe/ProceduralObjectTrace.cs:66` | `N` or `N/STRIDE`; not `0` |
| `MAPX_PROCOBJ_AT` | `probe/ProceduralObjectTrace.cs:73` | `x,z;x,z` |
| `MAPX_PROCOBJ_WATER` | `probe/ProceduralWaterTrace.cs:47` | non-empty and not `0` |
| `MAPX_GJK_TRACE` | `probe/GjkTrace.cs:26` | path to an input file |
| `MAPX_RAYCAST_TRACE` | `probe/RaycastTrace.cs:27` | path to an input file |
| `MAPX_QUAT_TRACE` | `probe/QuatTrace.cs:23` | path to an input file |
| `MAPX_SLERP_TRACE` | `probe/SlerpTrace.cs:22` | path |

Three names mean different things on the two sides. The processes are separate, so they do not
collide, but a shell that exports one for a capture and then runs `worldgen` carries it over:

| variable | probe | crate |
|---|---|---|
| `MAPX_ASSET_RULES` | `probe/AssetRuleSweep.cs:61` — sweep scope: `*` or a comma-separated list; empty or `0` is off | path to an `assetrules.json` |
| `MAPX_PROCOBJ_ALPHA` | `probe/ProceduralObjectAlpha.cs:49` — on by default; `0` turns it off | path to a `procobj-alpha.bin` |
| `MAPX_HEIGHT_TRACE` | `probe/HeightTrace.cs:30` — positive integer limit | presence flag |
