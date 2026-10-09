# Merging `main` (921b565) into `stages-next` (91ae31d)

> **Finished 2026-09-03 — read `docs/history/CONSOLIDATION.md` first.** The second round of main's work is
> merged, stage by stage. Two of this document's conclusions did not survive contact:
>
> - **§(d) over-estimates the remaining work by an order of magnitude.** Counting registries rather
>   than files: `stages-next` registers 42 stage classes to main's 34, and only *three* are
>   main-only. The nine-stage "(d) family" was almost entirely duplicates on the losing side, so
>   nothing was ported onto this branch's `terrainmodifier` except the two dungeon stages.
> - **The closing "open question for a human" is answered**, from the decompiled `World` rather than
>   by choosing a lane. See docs/history/CONSOLIDATION.md; the short form is that the round trip happens once in
>   `AddPrefab`, so it belongs to callers holding a pre-`AddPrefab` rotation, and this branch's
>   convention is right for the captured-transform callers it has.
>
> Everything below remains accurate as the inventory of the *first* merge and as the record of which
> implementation won each duplicate. It is history now, not a plan.

Inventory produced 2026-09-02 on branch `lane-merge`, forked from `stages-next` 91ae31d.
Merge base of the two branches is **ec66102**.

This file is the deliverable even if the merge is not finished. It classifies every path `main`
touches, records which implementation wins each duplicate **and on what evidence**, and states
precisely what blocks the rest.

## Why `git merge` alone is wrong here

Both branches ported stages in parallel off ec66102. The trees merge *almost* cleanly, and the
clean part is the dangerous part:

- **8 stage classes end up registered twice.** `registry.rs` is append-only by design, so both
  branches appended to `all()` and git takes both blocks with no conflict. `registry::find` returns
  the *first* entry matching the class with `description: None`, so `main`'s block — appended
  second, but ordered before some of HEAD's — silently decides which port runs. Nothing warns.
- **`pathfinder.rs` was moved by both branches to different destinations** (`stages/pathfinder.rs`
  on HEAD, `pathfinder.rs` on main). A rename/rename that can resolve to two live copies.
- Only 4 source paths actually collide as add/add (`terrainmodifier.rs`, `terrainplacement.rs`,
  `rail_layout.rs`, `powerline_topology.rs`, plus their `tests.rs`). Everything else lands silently.

Treat a clean merge as evidence of nothing.

## Classification

Counting from `git diff --name-status ec66102 <branch>`: `main` touches 150 paths, of which 32
collide with a path HEAD also touches and 118 are main-only.

### (a) NEW — no counterpart on `stages-next`. Take as-is.

Docs / harness / probe — no crate coupling:
`docs/perf/PERF-EROSION.md`, `docs/perf/PERF-PLACERS.md`, `docs/spec/STAGE-GRAPH.md`, `docs/deploy/WORKER-HARDWARE.md`, `Taskfile.yml`,
`process-reuse/README.md`, `probe/DecorDump.cs`, `probe/DungeonDump.cs`,
`probe/EnvironmentVolumeDump.cs`, `probe/MonumentDump.cs`, `probe/PlacerCounters.cs`,
`probe/PrefabRules.cs`, `scripts/perf/mem.ps1`, `scripts/perf/throughput.ps1`,
`scripts/perf/tests/vmhwm-parse.tests.ps1`.

Standalone crate modules — no dependency on any duplicated module:
`bundletex.rs` (+`cache.rs`, tests), `texturedata.rs`, `envvolume.rs`, `domain.rs`, `mem.rs`,
`terrainmap.rs`, `pathconnect.rs`, `profile/bandwidth.rs`, `profile/table.rs`,
`cli/mem.rs`, `cli/envvolumes.rs`, `cli/acos.rs`, `cli/cost.rs`.

New stages that are *registered* on main and so produce new sweep rows:
`stages/textures.rs`, `stages/terrain_mesh.rs` — **low coupling, safe**.
`stages/decor_whitenoise.rs`, `stages/decor_valuenoise.rs`, `stages/monuments_roadside.rs`,
`stages/dungeon_base*` (8 files) — **coupled, see (d)**.

New stages that are *not* registered on main (CLI-driven only, no sweep row):
`stages/cliff_chain.rs`, `stages/cliffs_uniform.rs`, `stages/place_cliffs.rs`,
`stages/decor_uniform.rs`, and their `cli/cliffchain.rs`, `cli/cliffs.rs`, `cli/decor.rs`,
`cli/placer.rs` drivers. **Coupled, see (d).**

`placer/` (mod, folders, oracle, rules, slice + tests) — new, but the shared substrate every
coupled stage above is built on. **See (d).**

### (b) DUPLICATE — a second port of something `stages-next` already has

| stage class | main | stages-next | keep | why |
|---|---|---|---|---|
| `PlaceMonumentsOffshore` | `stages/monuments_offshore.rs` | `stages/offshore.rs` | **stages-next** | docs/status/COVERAGE.md: PASS 2 spawns at both sizes. Registered with a written rationale (the `euler_angles_yaw` ulp gate that held it back is recorded as met). main's has no sweep row. |
| `PlaceRoadObjects` | `stages/road_objects.rs` | `stages/pathobjects::road` | **stages-next** | 3 instances scored: Road Substations PROVEN both sizes; Road Objects + Telephone Poles PASS @1000, FAIL @4500 (8/430 and 14/808 positions). A measured 2-of-3 beats an unmeasured unknown — but see "open question" below. |
| `PlaceRiverObjects` | `stages/river_objects.rs` | `stages/pathobjects::river` | **stages-next** | PROVEN @4500 (topology + 663 spawns). |
| `PlacePowerlineObjects` | `stages/powerline_objects.rs` | `stages/pathobjects::powerline` | **stages-next** | Both instances PROVEN @4500 (23 and 62 spawns). |
| `PlaceWaterTreatmentPipes` | `stages/water_treatment_pipes.rs` | `stages/decoruniform::water_treatment_pipes` | **stages-next** | PROVEN @4500, 2 instances. |
| `PlaceJungleVines` | `stages/jungle_vines.rs` | `stages/decoruniform::run` | **stages-next** | PROVEN @4500, 2 instances. |
| `GenerateRailLayout` | `stages/rail_layout.rs` | `stages/rail_layout.rs` (add/add) | **stages-next** | PROVEN @4500 — placement + Rail (6 paths, 1683 nodes). |
| `GeneratePowerlineTopology` | `stages/powerline_topology.rs` | `stages/powerline_topology.rs` (add/add) | **stages-next** | Scored (trivially — `Process` is empty by design; registered as a tripwire). Equivalent on evidence; keep the incumbent rather than churn a green row. |

Non-stage duplicates:

| module | main | stages-next | keep | why |
|---|---|---|---|---|
| `terrainmodifier` | flat, `Modifier` is an **enum**, `TerrainModifier` the struct, `apply_all(&mut Context)` | `Kind` enum + `Modifier` struct + `Maps<'a>`, split into `read.rs`/`splat.rs` | **stages-next** | HEAD's module header documents that it is *already* the reconciliation of two lanes ("a union rather than a choice"), covers all seven `TerrainModifier` subclasses, and carries the wide `terrain_carve::map_index` that the non-power-of-two height map requires. It backs every PROVEN monument/object row. |
| `terrainplacement` | flat + `passes.rs`/`read.rs`; `TerrainPlacement`, `apply_all`, `guids` | `apply.rs`/`bake.rs`/`maps.rs`/`mountain.rs`; adds `Kind`, `Guids`, `Live`, texture loading, `masked_splat`/`masked_biome`, cliff topology+splat | **stages-next** | Strict functional superset, and it is what `monument_terrain` (PROVEN both sizes, 7 registered instances) runs on. |
| `pathfinder` | moved to `src/pathfinder.rs` (65% similar) | moved to `stages/pathfinder.rs` (90% similar) | **stages-next** | HEAD's is a near-pure move of the reviewed file; main's is a 35% rewrite with no sweep row of its own. Rename/rename — must be resolved by hand or both copies survive. |
| `Matrix4x4` | `matrix4x4.rs` | `matrix.rs` | **undecided — see below** | Different names, so they do **not** collide; both can coexist. No stage on HEAD imports `matrix4x4`; nothing on main imports `matrix`. Lowest-risk resolution is to take main's alongside, then de-duplicate in a follow-up. |
| `decor_uniform` vs `decoruniform` | `stages/decor_uniform.rs` (unregistered) | `stages/decoruniform.rs` (registered, PROVEN) | **stages-next for the stage** | main's `decor_uniform` is used as a *library* by its `jungle_vines`/`water_treatment_pipes`/`decor_valuenoise`; it is not itself registered. Dropping main's stage duplicates means this module's only remaining consumers are the (d) family. |

### (b2) DUPLICATE, second pass — found only by reading module headers

The pairs above were found by path collision and by comparing `registry.rs`. That method is blind
to a duplicate under a different filename in a different directory. A header-by-header sweep of
every main-only module found **six more**, none of which git will flag:

| job | main | stages-next | keep | why |
|---|---|---|---|---|
| `TextureData` + its five decoders (`DecodeVector`/`DecodeShort`/`DecodeInt`…) | `texturedata.rs` | `placementmaps.rs` + `placementmaps/map.rs` | **stages-next** | Feeds `terrainplacement/apply.rs`, which backs the PROVEN `monument_terrain` rows. |
| guid → `TerrainPlacement` texels | `bundletex.rs` + `bundletex/cache.rs` | `terrainplacement/bake.rs` + `tools/placementbake/` | **stages-next** | Same job, two mechanisms: main reads `monuments.bundle` in-process with a disk cache; next consumes a pre-baked `placements.bin`. Next's is what docs/guides/PLACEMENT-BAKE.md documents and what the proven path uses. main's is arguably the more convenient mechanism and is worth revisiting *after* the merge. |
| reading `assetrules.json` | `placer/rules.rs` + `placer/folders.rs` | `assetrules.rs` + `assetrules/load.rs` | **stages-next** | Next's `load.rs` also refuses gates it does not run, which is the safety property the sweep depends on. |
| byte-scan slice of the 1.09 GB `monuments.json` | `placer/slice.rs` + `placer/folders.rs` | `monumentrules.rs` | **stages-next** | Identical problem and identical solution. main adds a cross-process `%TEMP%` cache — a real improvement, and the one piece of `placer/` worth salvaging on its own merits. |
| `TerrainPathConnect` endpoints for road/rail pathfinding | `pathconnect.rs` | `stages/monuments.rs` | **stages-next** | Consumed by next's `road_layout`/`rail_layout`, both PROVEN. Keeping next's layout stages makes main's `pathconnect` dead code. |
| the placement oracle a placer stage is scored against | `placer/oracle.rs` | `spawndump.rs` | **stages-next** | Not a byte-level duplicate — different sources. main reads `landmarks.json` (monument tier only); next reads `world.json`'s `spawnTimings` (the whole object tier, with folder-based stage attribution), which is what `StageOut::prefabs`/`SpawnClaim` is built on. Next's is strictly broader. |

`terrainmap.rs` is a near-miss: main factors the non-generic `TerrainMap` base (`Index`,
`Coordinate`, `ApplyFilter`) into its own module, where stages-next inlines the same walk into
`terrainmodifier.rs` and `terrainplacement/apply.rs`. Nothing lands silently — but taking it leaves
the crate with two `ApplyFilter` transcriptions, which is exactly the state this merge exists to
avoid.

**Consequence for the plan.** `bundletex`, `texturedata`, `pathconnect` and most of `placer/` were
in my (a) "new, take as-is" list on the first pass. They are duplicates. What actually remains
genuinely new and uncoupled is much smaller than it first appeared:

- `envvolume.rs` — `EnvironmentManager.Check(OBB, …)`, the layer-18 gate. No counterpart.
- `domain.rs`, `mem.rs`, `cli/mem.rs`, `profile/bandwidth.rs`, `profile/table.rs` — instrumentation.
- `stages/textures.rs`, `stages/terrain_mesh.rs` — complementary to next's `mapfile/` (which is the
  LZ4/protobuf `.map` *container* writer; main has no LZ4 code at all).
- main's edits to shared files: the erosion work, `unity.rs`, `splatmap.rs`, `par.rs`, `profile.rs`.
- the docs, probe dumps and scripts.

### (c) MODIFICATION of a shared file — reconcile by hand

Both branches modified these; git will merge most cleanly but the semantics need checking:

`worldgen/src/lib.rs` — both add `pub mod terrainmodifier;` and `pub mod terrainplacement;`. The
module *declarations* merge cleanly; the *files* behind them are an add/add conflict. Take the
union of the remaining `pub mod` lines.

`worldgen/src/stages/registry.rs` — **the critical file.** Both appended to `all()`. Must take
HEAD's block entire plus only main's 6 non-duplicate lines. `StageCtx` also diverges structurally:
main adds `par: Par` and `profile: &'a profile::Shared`; HEAD adds `StageOut::prefabs:
Option<SpawnClaim>`. These are additive and the union is well-defined, but every `StageCtx`
construction site in `cli/stage.rs` must be updated.

`worldgen/src/stages/mod.rs`, `cli/mod.rs`, `cli/args.rs`, `cli/stage.rs` — declaration lists and
dispatch; union, minus the dropped duplicates.

`quat.rs` + `quat/tests.rs` — both extend. HEAD adds `add_prefab_euler_round_trip` /
`euler_angles`; main adds its own helpers. Needs a hand union; **quat is bit-exactness-critical**.

Remaining shared-file modifications, mechanical union expected:
`docs/spec/NATIVE-READING.md`, `docs/history/PORT-STATUS.md`, `probe/StagePatches.cs`, `scripts/capture/probe-run.ps1`,
`worldgen/README.md`, `decor.rs`, `flags.rs`, `monumentdump.rs`, `native.rs`, `path.rs`,
`sample.rs`, `stages/powerline_layout.rs`, `stages/river_layout.rs`, `stages/road_layout.rs`,
`stages/road_layout/costmap.rs`, `stages/road_layout/tests.rs`.
Both branches delete `stages/road_layout/monuments.rs` — agreement, no action.

main-only modifications of files HEAD left alone (take main's side wholesale):
`maps.rs`, `mathx.rs`, `par.rs`, `placement.rs`, `prefaborder.rs`, `profile.rs`, `spawnfilter.rs`,
`splatmap.rs`, `unity.rs`, `terrainanchor.rs`, `stages/cliff_topology.rs`,
`stages/erosion*.rs` (6 files), `stages/erosion_splat.rs`, `stages/river_texture.rs`,
`stages/terrain_carve.rs`, `cli/common.rs`, `cli/erosion.rs`, `cli/monuments*`,
`worldgen/Cargo.toml`, `worldgen/Cargo.lock`.

Caution: `terrainanchor.rs`, `splatmap.rs`, `unity.rs`, `sample.rs` and `stages/terrain_carve.rs`
are read by HEAD's `terrainmodifier`/`terrainplacement`. Taking main's edits there changes code
under a PROVEN row, so the sweep must be re-run after, not assumed.

### (d) BLOCKED — main's new stage family, coupled to the losing modules

`placer/*`, `stages/place_cliffs.rs`, `stages/cliffs_uniform.rs`, `stages/cliff_chain.rs`,
`stages/decor_uniform.rs`, `stages/decor_valuenoise.rs`, `stages/decor_whitenoise.rs`,
`stages/dungeon_base*`, `stages/monuments_roadside.rs`.

Every one of these imports `crate::terrainmodifier::{self, TerrainModifier}` and/or
`crate::terrainplacement::TerrainPlacement` — **main's** versions, whose types are not merely
different but *inverted*: `Modifier` names the enum on main and the struct on HEAD. `apply_all`
takes `&mut Context` on main and `&mut Maps` on HEAD.

Keeping HEAD's modules (decided on evidence above) therefore does **not** break these stages
cosmetically — it breaks them at ~40 call sites across 20 files, each of which is a
bit-exactness-sensitive rewrite. Of the nine stages, only four (`decor_whitenoise`,
`decor_valuenoise`, `monuments_roadside`, `dungeon_base`) are registered and would produce a sweep
row to catch a mistranslation; the other five are CLI-only and would have **no oracle at all**.

**This family is where the merge's whole coverage payoff sits**, which is worth being blunt about.
`GenerateTextures` and `GenerateTerrainMesh` — the two stages that *did* land — are NOMOVE at both
sizes and read VACUOUS, by their own module headers' admission; they add zero to the sweep. The
instances that would genuinely move docs/status/COVERAGE.md's 44-of-93 are the ones deferred here:
`PlaceDecorWhiteNoise` ×3, `PlaceDecorValueNoise` ×4, `PlaceMonumentsRoadside`, `GenerateDungeonBase`
— eight instances that show real layer movement at 4500. Landing them is the next piece of work,
and it is worth doing; it is simply not something a merge can do safely in one step.

**How big is the adaptation, exactly?** Smaller than the type inversion suggests. main's stages
never *construct* a modifier — they only call three things:

```
terrainmodifier::read(json) -> Vec<TerrainModifier>          # next: -> Vec<Modifier>
terrainmodifier::apply_all(&mods, context, pos, rot, scale)  # next: (&mut Maps, &mods, pos, rot, scale)
struct field: modifiers: Vec<TerrainModifier>                # next: Vec<Modifier>
```

That is 8 `apply_all` sites, 4 `read` sites and 3 type annotations — coverable by a type alias plus
one `Context`→`Maps` adapter, not 40 hand rewrites.

**But there is one real semantic difference, and it is the reason this is deferred.** main's
`apply_all` begins by round-tripping the rotation:

```rust
let rot = quat::add_prefab_euler_round_trip(rot);   // main/terrainmodifier.rs:104
```

stages-next's `apply_all` does **not**, and `add_prefab_euler_round_trip` has no caller anywhere on
stages-next. So the two lanes disagree about whether `World.AddPrefab`'s
`Quaternion.Euler(rotation.eulerAngles)` is applied inside the modifier walk or by the caller
beforehand. Both can be self-consistent if their callers pass different conventions — but an adapter
that guesses wrong changes every modifier's world position by a rotation that is *almost* identity,
which is precisely the class of error that produces "8 of 430 positions differ" rather than an
obvious break.

stages-next's convention is the one with measured evidence: its three `apply_all` callers
(`decoruniform`, `monument_terrain`, `pathobjects/spawn`) back nine PROVEN instances at 4500.
main's has none. Settling this needs someone to read `World.SpawnPrefab` and decide, not a merge.

This is a port, not a merge, and it is the honest boundary of this task.

## Plan of record

1. Inventory (this file). ✅
2. Merge with `--no-commit`, then hand-reconcile: HEAD wins every (b); take (a) except the (d)
   family; union the (c) files.
3. Keep `registry.rs` coherent — HEAD's block verbatim, plus main's `GenerateTextures` and
   `GenerateTerrainMesh` only. No class registered twice.
4. Re-measure against both traces and `cargo test --release`.
5. Leave (d) for a follow-up that ports them onto HEAD's `terrainmodifier`/`terrainplacement`,
   one stage at a time, each landed only when its own sweep row is green.

## What the merge actually turned up

Executed as planned. `git merge --no-commit` reported **26 conflicted paths** and auto-merged
everything else — including every one of main's duplicate stage files, exactly as predicted. Five
things only showed up once the compiler saw the result:

1. **`git checkout --ours` silently corrupts a rename/rename.** Both branches moved
   `road_layout/pathfinder.rs`, to `stages/pathfinder.rs` (here) and `pathfinder.rs` (main).
   Resolving with `--ours` produced a **488-line splice of both versions** with no conflict markers
   — it failed to compile on an unclosed delimiter 89 lines past the real file's end. The seven
   *add/add* resolutions done the same way were all byte-identical to their source; it is only the
   rename/rename that misbehaves. Restored from the commit instead.
2. **`quat.rs` and `path.rs` auto-merged into duplicate definitions.** Neither conflicted, because
   each lane appended to a different part of the file. `quat.rs` ended up with two `make_positive`
   (this side's `f32`, main's `Vec3`) and two whole euler decompositions; `path.rs` with two copies
   of four `PathList` accessors. Both restored to this side's version — the one nine PROVEN rows
   run on. main's quaternion stack (`angle_axis`, `normalize_safe`, `add_prefab_round_trip`,
   `quaternion_to_euler`) was reachable only from the stages that did not survive, so it would have
   been dead code.
   **Exception:** `quat::angle_axis` is kept. `Decor::Flip` is a genuinely new `decor.rs` variant
   from main and its only caller, and this side had no `AngleAxis` at all — so it adds a function
   rather than a second spelling of one.
3. **`envvolume.rs` had to go with the (d) family.** It is genuinely new — the
   `EnvironmentManager.Check` layer-18 gate — but it imports
   `stages::dungeon_base::geometry::{intersects, obb_from_size, to_bounds}`, and `dungeon_base` is
   deferred. Dropped with `cli/envvolumes.rs`; restore both when `dungeon_base` lands.
4. **`terrain_carve.rs` had been rewritten to delegate to `terrainmap.rs`.** Since `terrainmap` lost
   (b2), its `map_index`/`map_coordinate` re-export dangled — and `terrainmodifier` depends on
   `terrain_carve::map_index`. Restored to this side's version, which defines them itself.
5. **The `rustmap-assets` dependency went with `bundletex`.** It was that module's only consumer,
   and its `../../viewer/crates/rustmap-assets` path does not resolve from a worktree in any case.

## Result, measured

Baseline re-measured on this machine before touching anything, and it reproduced the brief's
figures exactly. Both sweeps re-run after the merge, with `Get-Process worldgen` confirmed clear
first (the other live `worldgen.exe` belonged to the `session-stages` worktree — a different
binary in a different target directory, so no relink race).

| | baseline (91ae31d) | after the merge | delta |
|---|---|---|---|
| `1000-12345-all2` | 26 passed, 0 failed, 29 skipped | **26 passed, 0 failed, 31 skipped** | +2 SKIP |
| `4500-1337-connect` | 49 passed, 0 failed, 7 skipped | **49 passed, 0 failed, 9 skipped** | +2 SKIP |
| `cargo test --release` | 244 passed, 0 failed | **275 passed, 0 failed** | +31 |

**No row changed state.** Passes and failures are identical at both sizes, and there is no `FAIL`
or `STALE` anywhere in either run. The four extra SKIPs are the four *new* rows — the two stages
this merge registered, at one instance each per size:

```
GenerateTerrainMesh@161   SKIP   every claimed output is byte-identical in the capture …
GenerateTextures@351      SKIP   …
GenerateTerrainMesh@162   SKIP   …   (4500)
GenerateTextures@7220     SKIP   …   (4500)
```

That is the honest outcome and not a disappointment: both stages' own module headers say they are
**vacuous by construction** — `Process` copies maps into `World`'s dictionary and mutates no terrain
state, so an identity port would pass. Their real evidence is the pair of unit tests scoring
`world_maps`/`world_map` byte-for-byte against the captured `layers/*.bin`, and those are among the
31 tests gained.

**Coverage is unchanged at 44 of 93 instances.** Registered instances go 47→49 at 1000 and 48→50 at
4500; every one of the additions is trivially exact.

**On the test count.** 275, not ≥310. 310 was `main` standing alone with its own `placer`,
`bundletex`, `texturedata`, `matrix4x4`, `dungeon_base`, cliff and decor modules; those lost or were
deferred, and their tests went with the code they test. The 275 is 244 + 31 genuinely new tests from
the `main` work that survived (erosion, `unity`, `profile`, `mem`, `domain`, `decor`, `sample`, and
the two new stages). Two of main's `road_layout` tests were also dropped: they pin `Frontier`, an
API of main's `pathfinder.rs` rework, which lost.

## Open question for a human

`PlaceRoadObjects` is the one duplicate where the incumbent is **known to fail**: Road Objects and
Telephone Poles each miss a handful of spawn positions at 4500 (8/430, 14/808) while passing at
1000. main's `road_objects.rs` is an independent 1255-line port of the same class and might not
have that defect — but measuring it requires first porting it onto HEAD's `terrainmodifier` and
`terrainplacement`, i.e. the whole of (d). It is kept out of this merge, not dismissed.
