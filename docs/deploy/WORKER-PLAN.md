# What stands between the port and a generation worker

Written 2026-09-11/12 on `lane-worker`, against build 287 at 12345/1000. Current target:
[TARGET-BUILD](../status/TARGET-BUILD.md); the rules and architecture below carry over, the numbers
are 287's. Measurement
tables, derivations and retracted figures:
[WORKER-PLAN-evidence](../../claude_docs/research/2026-10-03-doc-trims/WORKER-PLAN-evidence.md).

The port is not short of arithmetic. It is short of a way to run without a capture, and that is
several separate gaps, not one.

Where it stood at 09-12: trace-free `generate` at 12345/1000 emits a `.map` with all seven layers
EXACT, 792 of 792 prefabs, 3 of 3 paths, at the reference's own size, and `--snapshots` reports no
first divergence over 89 stages (§7r). What still comes from captures is per-build data — rules,
schedule — not per-seed data (§2, §4).

## 1. Rules for reading a map score

- Run the 4500 chain against `traces/4500-1337-connect`, never `full2` — `full2` carries no
  `placement-matrices.json`. Its remaining failures were one height cell from a 25129933 placement
  bake scored against a 287 trace, not a port defect. PERF-CHAIN's 4500 section still says otherwise.
- `generate --out` emits a `.map`; `mapfile --input OURS --truth THEIRS` diffs it per layer. Diff per
  layer and per element, never whole-file: the container is LZ4-compressed, so one wrong cell moves
  every byte after it. The `.map` also stores `DateTimeOffset.Now`, so identical worlds hash
  differently.
- `height` and `terrain` share a first differing offset because `terrain` is a snapshot of `height`.
- More stages running amplifies upstream error rather than introducing new error. A stage that is
  bit-exact in isolation can make every layer worse when fed wrong terrain.
- A count moving the right way is not progress. Stage counts rose while the output got worse; score
  the layers.
- A layer percentage is not a measure of how much code is wrong. One spurious placement at order 45
  was worth 1.05 points of height, a wrong road and 16 phantom tunnel segments (§7e-§7o).
- A stage running is not the same as a layer moving: `GenerateDungeonBase` added 53 prefabs and left
  three layers byte-identical.

## 2. What a trace still supplies, capability by capability

`traceaudit::capabilities` is the fixed list. Against a worker that has only `(seed, size)`:

| capability | trace-free? | how |
|---|---|---|
| `snapshots` | yes | only seeds the walk and scores it |
| `world.json` | yes | seed, salt, size — synthesised from the worker's arguments |
| `paths.json` | yes | generated and threaded through `StageCtx::paths`; `PathList` carries `hierarchy` |
| `procgenNodes` | yes | `StageOut::procgen` carries the `PathFinder.Node` chains (`road_ring`, `road_layout`) |
| `monuments.json` | artefact | per-prefab rules are static per build; `MAPX_MONUMENT_RULES` |
| `assetrules.json` | artefact | as above, `MAPX_ASSET_RULES` |
| `stages.jsonl` | artefact | the sequence is per build, every size alike; orders are not needed (§2a) |
| `landmarks.json` | derived | terrain half from the port's own selection; monument list from its own spawns |
| `env_volumes.json` | bake | `prefabbake` volume library composed onto placements (§3a) |
| `dungeon.json` | bake | `prefabbake --write-dungeon`/`--write-base`, entrances from spawns (§7) |

Every trace-free fallback is keyed on absence of the capture, not on an `exists()` guard.

### 2a. The stage sequence is seed-independent; the order numbers are not

Measured by diffing every `kind:stage` record across seeds (evidence §2a): same build and size gives a
byte-identical class/`Description` sequence; only the last five orders move with the seed.

`order` is a running record counter, and `ProcessProceduralObjects` emits one nested
`AddToHeightMap`/`AddToAlphaMap` record per prefab, so a world with more procedural objects pushes
every later order up. That is why STAGE-GRAPH says to read the order off `stages.jsonl` rather than
derive it.

A generation run does not need orders. They key snapshots, `--order N` and the registry — scoring
machinery. Generation needs the sequence, a function of `(build, size)`, so ship it as a per-size
artefact extracted from any trace at that size, like the rules and the placement bake. No `ShouldRun`
port is required for this.

Two limits, cheap to close: the 4500 comparison only reaches row 38, short of the `#41`–`#82` band
where a row emits a second record at that size; and all three traces are one build. A complete
second-seed 4500 capture closes the first.

### 2b. Two rules the driver taught

`worldgen generate` is the driver and the instrument: it reports what it could not run, per stage.

- An empty selection is an error wherever there is no capture to excuse it. Before that rule,
  nineteen monument stages reported `ok` while placing nothing, under a printed `no AddPrefab claim`
  per instance. A driver that reports "ran" for a stage that produced nothing is not an instrument
  (verify.ps1's VACUOUS verdict, COVERAGE §D).
- Do not make a synthesised `world.json` claim a captured build id so a stage can borrow a sibling
  trace's file. `runstate` keys on `(seed, salt, size, build)`; faking the build makes the driver work
  only for worlds somebody already captured — a better count for a worse capability.

The progression table is in evidence §2b.

## 3. Rules: capture now, bundle reader after

Decided 2026-09-11. Two routes, both feasible; take them in this order.

A — promote `assetrules.json` to a build-keyed artefact. `probe/AssetRuleSweep.cs` produces it and
`MAPX_ASSET_RULES` reads it from outside a trace. The loaded prefab set is decided by which folders
the enabled stages name, and per-prefab rules are static, so a capture of a world that exercises every
stage is the roster. Two seeds at 4500 load exactly the same 384 prefabs (evidence §3); a size-4500
rules capture is the roster. The worker still fails loudly on a prefab the artefact lacks — the
tripwire for the next build, not the next seed. A rules capture must carry `dungeonComponents`
(`"dungeonWalk": true`); captures older than `AssetRuleSweep.DungeonComponents` do not.

B — read the bundles. `tools/assetrulesbake`, following `tools/placementbake`: a standalone crate
with a machine-local path to `viewer/crates/rustmap-assets`, emitting an artefact. The coupling
between producer and port is the artefact, never the crate — worldgen has no dependencies and must
not acquire one. B is validated by diffing it against A, which is the reason to do A first even if B
is the destination.

What B has to get right:

- Type trees ship with script fields. A MonoBehaviour's identity is its `m_Script` PPtr into a
  MonoScript (`m_ClassName`), and that pointer must be resolved across files.
- The rule components are in `assetscenes.bundle`, not `content.bundle` or `monuments.bundle`.
- `TerrainPlacement`, `TerrainModifier` and `DecorComponent` are abstract; the concrete subclasses
  carry the data. `TerrainModifier` has nine concrete subclasses and `snapshots/src` names four;
  `DecorComponent` has none in the closure. Take the class list from a dump's `$type`, never from a
  decompile closure (evidence §3).
- The per-prefab modifier data is already in the rules capture, so B removes a capture dependency
  rather than reaching otherwise unreachable values. `env_volumes` is the exception: it comes from
  placed prefabs' colliders, which `assetrules.json` does not carry — §3a.
- The bundle also holds the stage components (`PlaceMonuments`, `PlaceDecor*`, …) whose serialized
  `Description` and `ResourceFolder` key the schedule, so §2a's sequence has a bundle route carrying
  the `ShouldRun` inputs. Not needed for the first worker; worth knowing before anyone ports
  `ShouldRun` by hand.

### 3a. `tools/prefabbake` — the env-volume library

Emits the per-prefab volume library (689 prefabs, 5116 volumes), keyed on the scene root GameObject's
name — the full asset path, which is what `env_volumes.json` records as each volume's `root`.
Validated per prefab against the capture and by composing baked locals with a captured placement
(evidence §3a): geometry agrees to f32 epsilon.

`EnvironmentVolumeTrigger.Awake` (and subclasses `TerrainCollisionTrigger`, `WaterVisibilityTrigger`)
adds an `EnvironmentVolume` — `Type` Underground, the trigger's `Center`/`Size` — to an active
GameObject that has none. The bake synthesises these (18 at 4500/1337, in `powerplant_1`,
`military_tunnel_1` and three caves) and marks the artefact `awakeVolumes`; the port refuses a library
without it. Completeness is tested per root against the capture (`envvolume::bake::tests`).

Traps, each of which was wrong at some point:

- Exclude the prefab root's own Transform. Asset-scene roots sit at their scene layout position;
  composing it in is worth up to 254 m and invisible in the artefact.
- `activeInHierarchy` separates templates from placements. Only the active volumes are queryable;
  the inactive ones are the asset scene's copies near the origin.
- The join key differs: inactive templates are recorded under the short root name (`lighthouse`),
  placed instances under the full asset path. Filtering on the short name selects the templates.
- Never key volumes by name. 78 volumes share 38 names; a name-keyed dict collapses them and presents
  as metre-scale position error with correct scales.
- A count check catches none of these. Compose against a value the game recorded.

On the port side:

- A volume with no `bounds` is silently invisible — `Volume::aabb_overlaps` returns `false` for
  `None`, a false accept. Composing bounds is mandatory, and a mesh volume without one must refuse.
- The OBB decomposition is not a precision risk. Unity's `lossyScale` readback is reproduced by
  composing in f32 and decomposing by column magnitude.

## 4. Order of work

1. Point the 4500 walk at `-connect` (done) and correct PERF-CHAIN's 4500 section (still owed).
2. Done: a second-seed rules capture at 4500 (`traces/rules-4242-4500`).
3. Done: `worldgen generate` (`c401d11`).
4. Done (2026-10-26): rules ship as `artefacts/<build>/rules/`, a mirror of the build's asset-state
   dumps — [QUICKSTART](../guides/QUICKSTART.md) "Artefacts". Route B still owed to shrink it.
5. Done (2026-10-26): the sequence turned out to be per build, not per `(build, size)` — identical
   at all six captured sizes — so one `artefacts/<build>/schedule/` serves every size
   ([QUICKSTART](../guides/QUICKSTART.md) "Sizes").
6. Monument path connectors: the `TerrainPathConnect` library is baked (§7c). Composing a world
   position carries the 1–2 ulp caveat of PORT-STATUS §D.1.
7. Produce `env_volumes` rather than read it: done via the §3a library, still short.
8. `procobj-alpha.bin`, `dungeon.json`, `procgenNodes`: closed (§7q/§7r, §7, §2).
9. Serialise the paths into the `.map`: done once `hierarchy` was ported. `chain --truth` still names
   what it borrows from a reference map; that list is the specification.
10. The bar is the patch count, as `chain`'s usage states: the port makes a map from a seed unaided
    exactly when that count reaches zero.

## 5. Build target and known gaps

- Build target. Decided 2026-09-11: build the worker against 287, where verification was strongest,
  and treat retargeting as a separate pass. Superseded — see
  [TARGET-BUILD](../status/TARGET-BUILD.md). A worker's maps match a live server only while its
  build matches.
- Prefab spawns are unscored by the layer board. The 09-11 lighthouse over-placement had exact
  terrain layers and a passing `verify.ps1`; only the spawn dump caught it. `chain --truth`'s
  `BYTE-IDENTICAL` is conditional on what it borrowed — read the borrowed line.

## 6. The driver on a seed with no capture anywhere

Seed 12345 has a dozen captures, which cannot distinguish trace-free from quietly borrowing a capture
of the same world. On 777001@1000, with nothing on disk, the driver hit the same blockers with the
same reasons and emitted a valid `.map` (evidence §6). The worker path does not rest on sibling
borrowing.

The structural limit: there is no truth `.map` for an uncaptured seed. An uncaptured seed measures
capability and never exactness; worker output quality is scoreable only on seeds the corpus holds, and
shipping arbitrary seeds trusts that exactness on captured ones generalises.

- `PlaceMonuments "Main Monuments"` places zero at size 1000 for every seed. 1000 is the minimum map
  size; don't re-investigate it.
- Read `carried:` as `{kind} {count}`, not as a path name: `paths [Road 0, Powerline 0]` means both
  kinds carried zero lists. `generate.rs` documents this.

## 7. The dungeon entrances are derivable, and need one new bake

`GenerateDungeonGrid` and `GenerateDungeonBase` want `dungeon.json`. Its five folder names are already
in `ctx.fields` (`TunnelFolder`, `StationFolder`, `UpwardsFolder`, `TransitionFolder`, `LinkFolder`),
so only `entrances` needs deriving:

| field | source |
|---|---|
| `name`, `position`, `rotation`, `lossyScale` | this run's own spawns |
| `pathConnects`, `tunnelConnects` | spawn transform ∘ prefab-local connects (§7c) |
| `dungeonVolume` — center, size, localPosition, localRotation | prefab component, baked |
| `gridLink` — upType, downType, priority, cellSize, up/downSocket{Position,Rotation} | prefab component, baked |

Entrances are the placed tunnel-entrance monuments; `check_entrances` already asserts the
name/position/rotation correspondence against the capture's spawns, so deriving them runs that check
backwards. `dungeonrules.json` does not help — it covers only the five tunnel folders; entrance prefabs
are monuments.

`linkId` is not a blocker for generation. It is a Unity instance id minted per process in load order
(`dungeon_base.rs`), but only scoring compares it, assembly runs off `index_of(folder)`, and an
entrance record carries none. A generating port mints its own; load order need not be reproduced.

### The bake's specification

Both components are plain serialized fields (verified in `snapshots/src/Assembly-CSharp`), so neither
needs collider geometry:

```
DungeonVolume    public Bounds bounds                       + its transform localPosition/localRotation
DungeonGridLink  UpSocket, DownSocket   (Transform refs)
                 UpType, DownType       (DungeonGridLinkType)
                 Priority, Rotation     (int)
```

`DungeonVolume.GetBounds` is the composition the port reproduces:

```
position += rotation * (transform.localRotation * bounds.center + transform.localPosition)
OBB(position, bounds.size, rotation * transform.localRotation)
```

Three things that silently produce a wrong library:

1. Unity serialises `Bounds` as `m_Center` + `m_Extent`; `size` is twice the extent.
2. Include-inactive differs between call sites. `DungeonDump.cs:325` takes the entrance's volume with
   `GetComponentInChildren<T>()` (inactive skipped); `:435` builds the rules library with
   `(true)`. Deriving entrances must use the former.
3. `UpSocket`/`DownSocket` are PPtr references to Transforms, not inline poses, and nullable. A null
   must survive as a null, not a zero.

### 7a. `prefabbake --write-dungeon`

One bundle pass emits both the env-volume and dungeon libraries (`prefab/dungeon.rs`, since
`ordered.rs`). Validated field by field against `4500-1337-full2/dungeon.json`, denormal epsilons
included (evidence §7a).

The entry is keyed on the monument (`ferry_terminal_1.prefab`), not the entrance. A second entry,
`train_tunnels/entrance_ferry_terminal.prefab`, has a `DungeonGridLink` on a GameObject with the same
name and different values. The entrance `name` in `dungeon.json` is the link child's GameObject name
and must not be the library key; resolve the spawn's prefab id through `assetrules` to the monument
path.

### 7b. `path_connects` needs a walk neither existing one was

`TerrainPathConnect` carries one field, `InfrastructureType Type`; the value wanted is
`transform.position`, a world position, so offline it means composing from the prefab root and
applying the placement. The same value feeds the monument path connectors (§4 item 6).

The dump takes them with `GetComponentsInChildren(typeof(TerrainPathConnect), true)` and `runfile`
keeps that order because the stage filters at the call site, so traversal order is load-bearing here
in a way it is not for env volumes. The env-volume walk composes from the root but is LIFO (siblings
reversed); the dungeon walk is in Unity order but one level deep.

### 7c. `ordered.rs` and the connect library

`ordered.rs` owns the ordered, compose-from-root traversal and collects `DungeonVolume`,
`DungeonGridLink`, `TerrainPathConnect` and `DungeonGridInfo`. `--write-connects` emits the connect
library. Neither earlier walk was changed.

An entrance owns a subtree, not a prefab: the dump takes `pathConnects` from the `DungeonGridInfo`'s
own `GetComponentsInChildren`, so a monument's other connects are not the entrance's. Anchor and
connect compose from the same root, so `placement ∘ local` is a world position for either. Validated by
predicting the anchor's local position before reading it (evidence §7c).

The `anchor` field is currently redundant with the stage's `ConnectionType` filter (in this build all
Tunnel connects are anchored and vice versa). It stays because it models the game's subtree scoping
rather than a coincidence `TerrainPathConnect` does not guarantee.

Refactor controls: env library md5 `e652c0c2…`, dungeon library `0ae49a98…`. Reordering the env walk
would move the first; re-baseline deliberately rather than let it drift.

### 7d. The dungeon runs trace-free

Each blocker needed its own absence key:

| what it wanted | where it comes from with no capture |
|---|---|
| `dungeon.json` entrances | `dungeonlib::derive_run` — folders from `ctx.fields`, entrances from spawns |
| `env_volumes.json` scene | `envvolumelib::scene_from_ctx`; `replacement` stays `None` |
| `landmarks.json` monuments | this run's own `Monument` spawns — only positions are read |
| `prefabs.json` oracle | scoring skipped, loudly; the stage's product is the spawns |
| the library parse, ×100 | `envvolumelib::cached` — parse once per process, compose per call |

`GenerateDungeonBase` follows the same pattern: `baselib` derives its record from the `--write-base`
library, four folder names off `ctx.fields`, and the `DungeonBaseLink` in each entrance's subtree.
Every layer improved or held (evidence §7d). The tunnel prefabs are unscored on this path; the
capture-backed `verify.ps1` rows still score them.

### 7e-7o. Finding the first divergence

Condensed; the hypotheses that died and their numbers are in evidence §7e-§7o.

- Use `generate --snapshots <trace>/snapshots`. Every stage is bit-exact given right input, so under
  `generate` the only question worth asking is which stage's output first differs from the game's. It
  diffs paths, then layers, at every stage and reports the first divergence once in the summary while
  the walk continues.
- Placement divergence is downstream of terrain divergence: the monument search samples the port's
  own terrain under `generate`. Find the first divergence before auditing any gate.
- When no skip counter fires and every modelled gate passes wide, a term is unmodelled. The one at
  order 45 was `Placed::dungeon_entrances`: a `DungeonGridInfo` registers when its prefab is
  instantiated, not when `GenerateDungeonGrid` runs, so `entrance_monuments_a` under `harbor_2`
  (order 37) is in the list at order 45. With it empty, the port invented a tunnel entrance, and that
  one placement also produced the `Road 0` 86-against-88 residual and 16 phantom dungeon segments.
  Without the dungeon libraries the list is empty again, so that case warns.
- To separate a missing term from a diverging candidate stream, compare against the game's recorded
  stream (`Outcome::record_scores`, `monumentreplay`, `4500-1337-score/monument-scores-*.bin`).
- A path-producing stage writes no layer, so a layer diff shows a route divergence only where it is
  consumed. `--snapshots` therefore diffs `paths.json` per stage, with exact `Vec3` equality.
- Don't reason a hypothesis to death from source when one `println` can say which branch runs.

### 7p. Starved stages

`road/topology.rs` and `rail/topology.rs` read path lists from `ctx.input_dir` instead of
`StageCtx::paths_of`, which `registry.rs` requires of every path-claiming stage. Under `chain` and
`verify.ps1` the boundary is the capture, so both scored perfect; under `generate` they saw zero paths.
`rails::read_rails` had the same shape. All three fixed. A proven stage that diverges on identical
compared inputs means some input is not being compared — look for what the stage fetches for itself.

`mapfile --truth` breaks topology down by flag; `missing N, extra 0` means a writer never ran.
`generate` used to stop at the first divergence, which skipped the second topology tier at the end of
the schedule (orders 345-353).

### 7q. `ProcessProceduralObjects` and `GenerateRoadMeshes`

At 12345/1000 only `GenerateRoadMeshes` matters among the mesh stages: rails are inert at this size,
`GenerateWireMeshes` is `TerrainMeta.Path.CreateWires()`, and road meshes attach `AddToHeightMap`.

| piece | source |
|---|---|
| template mesh | `prefabbake --write-pathmesh`: `GenerateRoadMeshes` path_id 392 holds `RoadMeshes`, 3 PPtrs into `content.bundle`; `RoadMesh` is null, so the fallback branch is dead |
| `PathMeshTemplate.GenerateImpl` | positions and indices only; the collider is `outputMeshes[0]` |
| PhysX raycast | `worldgen-lab raycast` (the `MAPX_RAYCAST_TRACE` oracle), built from a `-procobj` trace |
| `Apply` | cell rectangle from `Collider.bounds`, recorded in `procobj-meshes.bin` |

`bounds` is `meshes[^1].bounds` — the last of the three meshes, not the collider's. It sets `min`,
`size` and the segment count.

Build order keeps each claim separately falsifiable (`unity/procobj.rs`): generated mesh against
`Object::vertices`, raycast against `Hits::cells`, write against the layer snapshot.

### 7r. Every layer EXACT, and the four causes

Against `mapx-1000-12345-20260901131357` (1 593 152 bytes): every layer EXACT, 792 of 792 prefabs, 3
of 3 paths, emit at the reference's size, no first divergence on any of the 89 stages. `topology` and
`alpha` went EXACT with no topology or alpha stage touched — downstream of height, as predicted.

The height residual was four causes, none of them the raycast:

1. Merging the finished PhysX raycast (BV4 midphase, renormalised pose) moved one cell. A residual
   unmoved by a swap was never about the thing swapped.
2. `TerrainMeta.OneOverSize` is an f32 field (`1f / v.y`); five of the port's `normalize_y` copies
   divided in f64.
3. `BitUtility.Float2Short` has two regimes, one Burst call site and seven Mono, including
   `TerrainHeightMap.SetHeight`. The port had only the Burst spelling. `task decomp:regime` names them.
4. PhysX is handed `Transform.position/rotation/lossyScale`, and they come from different places:
   `rotation` is composed natively (`Quat::mul_native`); `position` and `lossyScale` are read off the
   matrix (`envvolumelib::decompose`). `lossyScale` is a decomposition, not a product of local scales.

The raycast residual is still there; it stops reaching the layer only because `SetHeight` quantises.
`cli::procobj` predicts 0.200 flips per 8 498 cells, so a clean run is not proof — another size or
seed may put a cell back on a boundary.

Regression at 09-12: 40/1 at 1000 and 75/0 at 4500, the one failure being `GenerateRailMeshes  NO
CLAIM`, which is size 1000 having no rails. Run the worktree's own `scripts/verify/verify.ps1`: it
resolves its binary as `$PSScriptRoot/../worldgen`, so the main tree's copy scores the main tree's
worldgen whatever `-Trace` you pass.

Instruments that stay:

- `mapfile`'s `pinpoint` lists every differing cell once a residual is small enough to name; the 8×8
  region map prints `0.0%` for a handful of cells.
- `MAPX_HEIGHT_WATCH=row,col` narrates one cell: every object that reached it, hit or miss, what it
  proposed, whether it won, and its signed distance to the nearest `Float2Short` boundary, with the
  absolute figure and metres of world `y`.
- `AddToHeightMap`'s pose-vs-matrix line is a free oracle for the composed pose: the matrix is
  validated against `Collider.bounds`, so recomposing from the pose and diffing needs no capture.
