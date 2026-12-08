# Parallel stage-port harness — scoping

Can one capture snapshot all 91 stage boundaries, turning each stage into an independent work item
for ~15 agents? **Yes, after one required probe fix.** Evidence below; verdict at the end.

## 1. How snapshotting is triggered today

`MAPX_SNAPSHOT` is a comma-separated list of stage class names, and **`*` for all is already
implemented**:

```
Snapshots.cs:27   var spec = Environment.GetEnvironmentVariable("MAPX_SNAPSHOT");
Snapshots.cs:30   if (spec.Trim() == "*") { _all = true; Trace.Log("snapshots: all stages"); return; }
Snapshots.cs:54   if (!_all && !_wanted.Contains(stage) && !_wanted.Contains(stage + "@" + order)) return;
```

A name may be qualified by order (`PlaceMonuments@39`) to pick one of the 18 instances that share
the class name (`Snapshots.cs:14`, used by `probe-run.ps1:114`). `MAPX_SNAPSHOT_FULL=1`
(`Snapshots.cs:25`, `:66-70`) additionally writes `water.bin` and `alpha.bin`.

`probe-run.ps1` has three profiles (`:96-148`) and none of them passes `*`; the default profile
hardcodes six class names (`probe-run.ps1:133`). So the *capability* exists and the *invocation*
does not. The capture would be:

```powershell
$env:MAPX_SNAPSHOT_FULL = '1'
pwsh -File C:\Users\Hexay\rust-map-explorer\rust-seed-reversal\scripts\probe-run.ps1 `
    -Seed 12345 -Size 1000 -Name 1000-12345-all -TimeoutMinutes 60
# with probe-run.ps1's default-profile MAPX_SNAPSHOT changed from the six names to '*'
```

**But `*` is a landmine today — see §4.**

## 2. What a snapshot contains, and whether it is enough to re-enter a stage

Per boundary directory `snapshots/<order>-<Stage>[-in]/` (`Snapshots.cs:59-75`):

| file | always? | source |
|---|---|---|
| `height.bin` `biome.bin` `topology.bin` `splat.bin` | yes | `Snapshots.cs:60-63` |
| `placement.bin` | yes | `Snapshots.cs:73` |
| `water.bin` `alpha.bin` | only `MAPX_SNAPSHOT_FULL=1` | `Snapshots.cs:66-70` |
| `paths.bin` + `paths.json` (rivers/roads/rails/powerlines, points **and** tangents, plus width/fade/splat/topology per path) | yes | `Snapshots.cs:74` → `PathDump.cs:27-35,51-79` |
| `landmarks.json` (Path.Monuments with transform + Bounds + verbatim `obbBounds`; DungeonGridEntrances) | yes | `Snapshots.cs:98-153` |
| `terrain.json` (Position/Size/OneOverSize/axis angles/OceanLevel/per-map res) | once per run | `Snapshots.cs:188-212` |

Run-level, written once at `WorldSerialization.Save` (`Baseline.cs:30-71`): `world.json`,
`statics.json`, `layers/*.bin`, `prefabs.json`, `paths.json`.

**Are the per-stage constants captured for all stages, or only the studied ones? All of them.**

- Instance fields: `StagePrefix` calls `FieldWalker.Instances(__instance)` unconditionally for
  *every* patched stage (`StagePatches.cs:132`) and writes them into every `stage` record
  (`StagePatches.cs:181`). Verified on the existing full run — `PlaceCliffsUniform` at order 111
  already carries its complete scene config in `traces/4500-1337/stages.jsonl`:
  `Filter{TopologyAny:Cliff, TopologyNot:Beach,Ocean,Decor,...}, ResourceFolder decor/cliff_hills,
  ObjectDistance 3.0, ObjectDithering 0.0, AnchorMode MaximizeHeight, FilterMode PivotPoint`.
- Statics: `Baseline.Statics()` loops `StagePatches.StageTypes` — every discovered
  `ProceduralComponent` subclass (`Baseline.cs:118`). `traces/4500-1337/statics.json` holds 28
  classes including `PlaceCliffs` and `PlaceCliffsUniform`.

So PORT-SPEC §4's "placement stages carry all their constants as scene data" holds for the whole
pipeline, not just the studied stages. **This is the strongest single result here.**

**What a snapshot does NOT capture — the real isolation limits:**

1. **Spawned prefabs are not attributed to a stage.** `prefabs.json` is the run-final aggregate
   (`Baseline.cs:58-60`). Every decor/cliff/object placer's *primary output* is therefore untruthed
   per-stage. Their side effects on the terrain maps *are* captured (in/out delta).
2. **No decor/cliff prefab rules exist anywhere.** `MonumentDump` hooks `PlaceMonuments.Process`
   only and reads `__instance.ResourceFolder` off it (`MonumentDump.cs:18`, `:88`). Nothing dumps
   bounds/filters for `decor/cliff_hills`, `decor/coastal_rocks`, etc.
3. **Meshes are not captured.** `GenerateTerrainMesh`, the four `Generate*Meshes`, and
   `CollateTrainTracks` write Unity meshes; no snapshot field holds them.
4. **Live scene state is unreproducible by design** — `CheckEnvironmentVolumes` is a PhysX overlap;
   only a count is dumped (`Snapshots.cs:149-152`).
5. **Rust-side gap:** `Context` has no `water`/`alpha` fields (`context.rs:14-23`), so even a
   `-FULL` capture is not yet loadable for the stages that need them.

## 3. Disk and time cost

Measured from the committed snapshots, not estimated. Per-boundary directory:

| layer | size 1000 | size 4500 |
|---|--:|--:|
| height (res 1025 / 4097, i16) | 2,101,250 | 33,570,818 |
| biome (512²/2048², 5 B) | 1,310,720 | 20,971,520 |
| splat (512²/2048², 8 B) | 2,097,152 | 33,554,432 |
| topology (512²/2048², i32) | 1,048,576 | 16,777,216 |
| placement (512²/2048², 1 B) | 262,144 | 4,194,304 |
| **base subtotal** | **6.50 MiB** | **104.0 MiB** |
| water (= height res) | 2,101,250 | 33,570,818 |
| alpha (512²/2048², 1 B) | 262,144 | 4,194,304 |
| **with `_FULL`** | **8.76 MiB** | **140.0 MiB** |

`paths.bin` and `landmarks.json` are noise (32 KB and 10 KB at the largest observed).

91 stages × 2 boundaries = **182 directories**:

| | base | `_FULL` |
|---|--:|--:|
| size 1000 | 1.16 GiB | **1.56 GiB** |
| size 4500 | 18.5 GiB | **24.9 GiB** |

**Halve both with dedup.** `After(N)` and `Before(N+1)` write byte-identical maps — only `ShouldRun`
runs between them and it mutates nothing. 92 unique boundaries, not 182: **0.85 GiB @1000,
12.5 GiB @4500**.

Time: stage work is 19.7 s @1000 and 274 s @4500. The added cost is I/O plus GC — `ToByteArray()`
allocates a fresh copy per map per write, so 4500 churns ~25 GB of managed byte arrays, all LOH.
Expect **~1 min @1000** and **~10-20 min @4500**. `probe-run.ps1`'s default `-TimeoutMinutes 20`
(`:37`) is marginal at 4500; raise it to 60.

**Is size 1000 enough to start? Yes, for plumbing — no, for proof.** Every stage runs at 1000
(STAGE-GRAPH has a `ms@1000` for all 90 rows) and 1.56 GiB is trivially committable. But nine stages
are ~0 ms at 1000 (`GenerateRiverTerrain` 0.0, `GenerateRailRing` 0.0, `GenerateRailTexture` 0.0,
`PlaceCliffs` 53 ms vs 8166 ms) — a stage that does nothing yields an identical in/out pair, and a
port that does nothing passes it. Start at 1000; **a 4500 capture is required before any of those
stages may be called verified.**

## 4. Required code change to `probe/`

**`MAPX_SNAPSHOT=*` as written would write ~1.3 TB and never finish.** `StagePatches.Run` patches
`ProceduralComponent`, `MonumentNode` **and** `ProceduralObject` subclasses with the *same*
prefix/postfix (`StagePatches.cs:44-61`), and `StagePrefix` calls `Snapshots.Before` unconditionally
(`StagePatches.cs:140`; postfix at `:170`). Measured in `traces/4500-1337/stages.jsonl`:

```
6426 records: 6336 "stage" + 90 "shouldRun"    max order 6425
6080 AddToHeightMap, 142 AddToWaterMap, 21 AddToAlphaMap   <- MonumentNode/ProceduralObject
  91 records whose type also has a ShouldRun  <- the actual ProceduralComponent stages
```

6,336 × 2 × 104 MiB ≈ 1.3 TB. **This is the one blocking change.**

- **Required — `probe/Snapshots.cs` + `probe/StagePatches.cs`.** Pass `__instance` from
  `StagePrefix`/`StagePostfix` (`StagePatches.cs:140,170`) into `Snapshots.Before/After`, and in
  `Snapshots.Dump` (`Snapshots.cs:49-54`) make the `_all` branch additionally require
  `instance is ProceduralComponent`. Explicit `_wanted` names keep their current behaviour. ~6 lines.
- **Strongly recommended — `probe/Snapshots.cs:49`.** `MAPX_SNAPSHOT_DEDUP=1`: skip the `-in` write
  when the previous order's `-out` directory exists, leaving a `same-as.txt` pointer (or a
  hardlink). Halves §3's numbers.
- **No change needed** for `_FULL`, statics, or per-stage fields — all already unconditional.
- **Optional, unlocks 34 more stages — new `probe/SpawnDump.cs`.** Attribute each spawned prefab to
  the running stage order (hook the `World.AddPrefab`/`Spawn` path, key on `StagePatches._order`),
  and extend `MonumentDump` past its `PlaceMonuments`-only hook (`MonumentDump.cs:88`) to load
  `decor/*` rule arrays. Out of scope for the first swarm.

**Gotcha for every agent: order is not derivable from STAGE-GRAPH's row index.** The `2*# + 1` rule
(STAGE-GRAPH:4) breaks at row #80 (`PlaceJungleVines` records orders 162 and 161, inverted by the
`base` call) and collapses after `ProcessProceduralObjects`, where the last six stages sit at orders
6417-6425. **Read the order from `stages.jsonl`, never compute it.**

## 5. Rust side — the generic standalone stage runner

Today one subcommand per stage, dispatched from a single match (`cli/mod.rs:25-40`) against a single
`USAGE` string and a single flag parser (`cli/args.rs:11-74`, `:127-165`). Fifteen agents each adding
a subcommand collide in **`cli/mod.rs`, `cli/args.rs`, `stages/mod.rs`, `lib.rs`** — four files, four
conflicts apiece.

Proposed shape, one subcommand added once:

```
worldgen stage --order N --trace TRACEDIR [--input SNAPSHOT-IN] [--truth SNAPSHOT-OUT]
```

- Resolves the boundary pair from `--order` + `--trace` via the existing `verify::snapshot_dir` /
  `verify::snapshot_before` (`verify.rs:248,270`), reads the class name and `fields` for that order
  out of `stages.jsonl`, and looks the implementation up by class name.
- **Registry, not a match.** `worldgen/src/stages/registry.rs` holds
  `pub struct StageImpl { class: &'static str, run: fn(&StageCtx) -> Result<StageOut, String> }`
  collected into a `linkme`/`inventory` distributed slice, so registering is a macro call **inside
  the stage's own file**. No agent edits `stages/mod.rs`, `cli/mod.rs`, `cli/args.rs` or `lib.rs`.
  If a new dependency is unwanted, make `stages/mod.rs` an `automod::dir!` plus a registry function
  whose body is one append-only line per stage — appends merge cleanly, mid-file edits do not.
- `StageCtx` = widened `Context` (add `water`, `alpha`, `paths`, `landmarks`, `fields`) +
  `StageOut` = the maps and paths the stage claims to have written; the runner diffs them against the
  `-out` snapshot with `verify::layer` (`verify.rs:12`) and returns a failure count, matching the
  existing exit-code contract (`cli/mod.rs:1-2`).
- **Each agent touches exactly two new files:** `worldgen/src/stages/<stage>.rs` and its `tests.rs`.
- `verify.ps1` replaces its per-stage `Invoke-Stage` block with one loop over `snapshots/*-*-in/`
  (one shared edit, done up front).

**All shared edits — widened `Context`, `registry.rs`, the `stage` subcommand, the `verify.ps1`
loop — must land in one commit before any agent starts.**

## 6. Which of the 67 unported stages are genuinely independent

| group | count | independent? | why |
|---|--:|---|---|
| **A. Terrain-map transforms** — River/Road/Rail Topology, Terrain, Texture (#12,13,14,28,37,38,39,40,41), Ocean/Cliff/Clutter Topology (#51,52,85,86,87), ErosionSplat (#71), Textures (#88), PowerlineTopology (#44) | **17** | **YES** | in and out are entirely maps + paths, both captured |
| **B. Path layout** — RailRing, RailLayout, RailBranching, RailSiding, RoadRing, RoadLayout ×2, PowerlineLayout (#23,25,26,27,33,34,35,43) | **8** | **YES** | consume maps + `landmarks.json` + `paths.bin`; produce paths, all captured verbatim by `PathDump.cs:51-79` |
| **C. Dungeon** — GenerateDungeonGrid (#24) | 1 | **partial** | entrances land in `landmarks.json`, but its prefabs do not |
| GenerateDungeonBase (#50) | 1 | **yes** — corrected 2026-09-02 | previously "output is spawned prefabs only". It is not: `prefabs.json` holds 53–57 `DungeonBase` entries and `dungeon.json` holds `segmentsTotal`, so the stage scores directly. Ported, 54/54 segments exact |
| **D. Meshes** — TerrainMesh, River/Rail/Road/Wire Meshes, CollateTrainTracks (#15,79,81,82,83,89) | 6 | **reclassified 2026-09-02** | `GenerateTerrainMesh` is **in scope and ported** — it is the sole producer of the `.map`'s `terrain` layer via `World.AddMap`. The other five mutate nothing a `.map` contains and are **out of scope**, not blocked: PORT-STATUS §F |
| **E. Prefab placers** — ProcessProceduralObjects ×2, PlaceRiverObjects, PlaceMonumentsRoadside, PlaceRoadObjects ×3, PlacePowerlineObjects ×2, PlaceCliffs ×2, PlaceCliffsUniform ×2, PlaceDecorUniform ×10, PlaceDecorWhiteNoise ×4, PlaceDecorValueNoise ×4, PlaceMonumentsOffshore, PlaceJungleVines | 34 | **no** | §2 limits 1 and 2 |
| | **67** | **25 fully + 1 partial** | |

**PlaceCliffsUniform / PlaceCliffs / PlaceDecorUniform — 43% of the 4500 run — are NOT in the first
swarm, and the harness alone does not fix that.** What the full capture *does* give them, which is
new and valuable: their complete scene config (`ResourceFolder`, `Filter` masks, `ObjectDistance`,
`ObjectDithering`, `AnchorMode`, `FilterMode` — already proven present at order 111), their statics
(`PlaceCliffsUniform{min/max/delta rotation_x,z}`, `PlaceCliffs{min_scale_delta, max_scale_attempts,
rotation range, offsets[]}` in `statics.json`), and their terrain in/out delta. What is still
missing is the prefab rule set and a per-stage placement oracle — both need the optional
`SpawnDump.cs` from §4.

**Superseded 2026-09-02.** That work is done: `DecorDump.cs` captured the rules and
`placer-counters.json` supplies the per-stage placement offsets, so all four placer classes are
ported and exact (docs/perf/PERF-PLACERS.md). This section's "NOT in the first swarm" verdict stands as history
only.

25 independent items for ~15 agents is comfortable headroom, with A and B able to run fully
concurrently: no stage in either group reads another's output through anything but a snapshot.

---

# GO

The mechanism exists, the constants are already captured pipeline-wide, and the cost is affordable.
One blocking probe bug (§4) stands between here and a 91-boundary capture.

**Ordered steps:**

1. **Fix `MAPX_SNAPSHOT=*`.** Gate `Snapshots.Before/After` on `instance is ProceduralComponent`
   (`probe/Snapshots.cs:49-54`, `probe/StagePatches.cs:140,170`). Without this the capture writes
   ~1.3 TB. Add `MAPX_SNAPSHOT_DEDUP=1` in the same commit.
2. **Add an `-AllStages` profile to `probe-run.ps1`** setting `MAPX_SNAPSHOT='*'`,
   `MAPX_SNAPSHOT_FULL='1'`, `MAPX_SNAPSHOT_DEDUP='1'`, `-TimeoutMinutes 60`.
3. **Capture size 1000 first** (~1 min of extra I/O, 0.85 GiB deduped) and audit that
   `snapshots/` holds 91 pairs and `stages.json` 91 ProceduralComponent records:
   ```
   pwsh -File C:\Users\Hexay\rust-map-explorer\rust-seed-reversal\scripts\probe-run.ps1 `
       -Seed 12345 -Size 1000 -Name 1000-12345-all -AllStages -TimeoutMinutes 60
   ```
4. **Land every shared Rust edit in one commit before spawning agents:** widen `Context` with
   `water`/`alpha`/`paths`/`landmarks`, add `stages/registry.rs`, add the `stage` subcommand to
   `cli/mod.rs` + `cli/args.rs`, and replace `verify.ps1`'s hardcoded stage list with a loop over
   `snapshots/*-in/`.
5. **Capture size 4500** in the background (12.5 GiB deduped, 10-20 min) — required before any
   near-zero-cost-at-1000 stage counts as verified. Keep it out of git; `.gitignore` it and record
   the path.
6. **Fan out 15 agents over groups A and B**, each owning one order, each writing exactly
   `worldgen/src/stages/<stage>.rs` + `tests.rs`, each scored by
   `worldgen stage --order N --trace <trace>`. Publish the order↔class map from `stages.jsonl` —
   **never let an agent compute an order from a STAGE-GRAPH row index.**
7. **Separately, not in the swarm:** scope `probe/SpawnDump.cs` (per-stage prefab attribution) and
   decor prefab rule capture. That is what unblocks the remaining 41 stages and the 43% of runtime
   in the cliff and decor placers.
