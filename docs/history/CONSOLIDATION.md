# Consolidating `main` into `stages-next` — what landed, and what did not

Executed 2026-09-03, stage by stage, each step built, tested and scored before the next.
Supersedes docs/history/MERGE-PLAN.md's (d) section, which over-estimated the work by a wide margin.

## MERGE-PLAN's estimate was wrong, in the useful direction

It framed main's decor, cliff, roadside and dungeon stages as a "(d) family" of nine deferred ports
blocked on a `terrainmodifier` type inversion. Counting the registries settles it: **`stages-next`
registers 42 stage classes, `main` 34**, and only **three** classes are main-only —
`GenerateDungeonBase`, `GenerateDungeonGrid`, `ProcessProceduralObjects`. Everything else main
registers, this branch already registered and had already measured. The decor and cliff stages were
never the payoff; they were duplicates on the losing side.

The real work was three stage ports, one union of a shared function, and one probe merge.

## What landed

| step | what | evidence |
|---|---|---|
| 1 | `ProcessProceduralObjects` | zero adaptation; still blocked on the `procobj-alpha.bin` fixture gap |
| 2 | `GenerateDungeonBase` | order 103, **54/54 segments, 4 layers EXACT, bit-exact** |
| 3 | `GenerateDungeonGrid` | order 49, **20/20 Dungeon prefabs, 4 layers EXACT, bit-exact** |
| 4 | `PlaceMonuments` accept chain, unioned | order 63 **12551/12551 EXACT**; order 37 unchanged, Boat-attributed — and correctly so: porting that gate later took it to **18639/18639 EXACT**, see PLACEMENT-SPEC |
| 5 | erosion flux fusion + `par` pool | the 512-iteration fixture passes every iteration |
| 6 | one probe from both lanes | `dotnet build -c Release` 0 errors |

`cargo test --release`: 364 passed, 0 failed. All six trace-backed `#[ignore]`d tests pass —
**`MAPX_TRACES` must point at the main tree**, because a worktree has no `traces/` and four of the
six then fail with what look like real diffs and are not.

## The round-trip question MERGE-PLAN left "for a human"

Settled from the decompiled `World`, not by picking a side:

```
AddPrefab   -> Serialization.AddPrefab(..., rotation, ...)   // RAW — this is prefabs.json
            -> rotation = Quaternion.Euler(rotation.eulerAngles)
            -> SpawnPrefab(..., rotation, ...)
SpawnPrefab -> ApplyTerrainPlacements(position, rotation, scale)
            -> ApplyTerrainModifiers(position, rotation, scale)
            -> prefab.Spawn(...)                              // the normalise is HERE
            -> spawnTimings.Add(... rotation ...)             // ROUND-TRIPPED
```

The round trip happens **once**, before both applies. So it belongs to whichever caller holds a
pre-`AddPrefab` rotation, and must not be applied by one holding a post-`SpawnPrefab` rotation.
`prefabs.json` and `landmarks.json` record the first kind; `spawnTimings` and
`placement-matrices.json` record the second.

Neither lane was wrong about the game. This branch's convention is kept — `apply_all` does not
round-trip, the call site does — because `monument_terrain` reads a captured spawn transform and
measured 470 height / 21 biome / 421 splat cells to zero by doing so, and main's `apply_all` would
have round-tripped it a second time. `quat::add_prefab_euler_round_trip` is a call-site helper here,
and its doc says which callers owe it. `dungeon_base`'s bit-exact topology layer is the test.

## One thing that did not land, and one that nearly didn't

### `MIN_ROTATION` — taken after all; the "contradiction" was a stale binary

**Resolved 2026-09-03, and the first version of this section was wrong.** It reported that `10` was
bit-exact here and main's `0` was not, and called that a contradiction between the decompiled source
and the measurement. There was no contradiction. The run that produced "`10` is bit-exact" never
rebuilt — the step did `git checkout` and then ran the binary, so it scored one built from different
source. This is PORT-STATUS's own tooling trap #1, walked into while writing a document that quotes
it.

With verified rebuilds, both arms run back to back in one tree:

| `MIN_ROTATION` | height | topology | splat | placement |
|---|--:|--:|--:|--:|
| **0** (taken) | **EXACT** | **EXACT** | **EXACT** | **EXACT** |
| 10 | 1096 differ | 21 differ | 36 differ | 81 differ |

And the mechanism is confirmed directly rather than inferred: instrumenting the accept point shows
both of order 109's chain placements landing at exactly **`j = 0, k = -1`** — the rung `10` never
tries. `cliff_tall_slope_l_a` and `cliff_tall_slope_l_b`, ladder 0.9.

The source side is settled at the IL, not at ILSpy's field ordering, which is a rendering:

```text
IL_0011: ldsfld  int32 PlaceCliffs::rotation_delta   // still 0
IL_0016: stsfld  int32 PlaceCliffs::min_rotation     // min_rotation = 0
IL_0022: ldc.i4.s 10
IL_0024: stsfld  int32 PlaceCliffs::rotation_delta   // = 10, only now
```

So `min_rotation == 0` at runtime, the sweep opens at `j = 0`, and its `k = ±1` rungs are the same
five poses evaluated twice contributing 0 to `parentAngle`. Order 109 is bit-exact and 111 is
vacuous-exact, as before.

The transferable part is not about the constant. **When an IL reading and a bit-exactness measurement
disagree, suspect the measurement**: IL has no build cache. Run `cargo build` unpiped as its own
command, check the exit code, check the binary's mtime is after the edit, and re-run both arms
before writing either down.

### `Snapshots` connect keys — a rename would strand the corpus

Both lanes independently wrote the same `TerrainPathConnect` world-pose walk, for the same measured
reason, and disagreed only on key names. This branch's `$worldPosition`/`$worldForward` win: they
have a live reader behind PROVEN 4500 road and rail rows, and every trace on disk carries them.
main's extra `rotation`, `lossyScale` and `nested` fields are dropped rather than renamed — nothing
reads them, and adding unread fields to a dump is how the next reader gets misled.

## The `.map`'s prefab section — 786 of 792 are the port's own (2026-09-03)

`chain --truth` used to substitute only the six map layers and the paths; the whole prefab section
came from the reference. It now substitutes **per category**, and at `12345`/`1000`:

| category | records | |
|---|--:|---|
| `Decor` | 682 | EXACT — six placer stages |
| `DungeonBase` | 53 | EXACT |
| `Road 0` | 31 | EXACT — `PlaceRoadObjects`, category is the path's `Name` |
| `Dungeon` | 20 | EXACT |
| `Monument` | 6 | **EXACT since 2026-09-04** — see below; was the reference's |

Per category and not per index because coverage is partial: a patched stage drops its records and
shifts every later index in the flat list, but cannot shift the order *within* a category it does not
write to. A category the chain claims the wrong number of keeps the reference's records and says so,
so a byte-identical emit can never be mistaken for a complete one.

Three findings, in order of how much they cost:

1. **`Serialization.AddPrefab` and `spawnTimings` bracket the same call and are not interchangeable.**
   The serialised record keeps the *raw* rotation as `eulerAngles`; `spawnTimings` keeps the
   quaternion that came back out of `AddPrefab`'s round trip. `crate::addprefab::Added::new` is the
   only place the port spells the conversion, so a stage cannot claim the wrong one by accident.
2. **The container cannot record the sign of a zero.** `write_vector` emits a component only when
   it is non-zero and `-0.0 != 0.0` is false, so both signs are the same absent field.
   `1000-12345-full3`'s `prefabs.json` and its `.map` disagree on 110 of 792 records and the file
   rebuilt from that dump is byte-identical. Hence `addprefab::Fidelity`: `Bits` against the dump,
   which since `NegativeZeroConverter` *can* record it, `Serialised` against a `.map`, which cannot.
   That is a fact about the file, not the `-0 == 0` tolerance BIT-EXACT-METHOD §3 forbids.
3. **`asinf` was finally reached.** 13 of the 682 `Decor` rotations were one ulp out in `x` alone —
   see docs/spec/NATIVE-READING.md, which had named that exact condition as the trigger to port it.

`mapfile --trace` now substitutes the prefab section from `prefabs.json` as well as the layers. That
is what earns `prefabs.json` the right to be an oracle anywhere else, and it is how (2) was measured.

## The last six — all 792 prefabs are the port's own (2026-09-04)

`chain --truth` at `12345`/`1000` now reports every category EXACT and the emit still
BYTE-IDENTICAL, and its borrowed line reads **"no prefabs"**: the `.map`'s prefab section is not
taken from the reference at all any more.

The six `Monument` records were never one gap. They come from **five instances in three groups**,
which the flat call order shows at a glance — indices 0, 1, 43, 776, 777, 778:

| idx | order | instance | prefab |
|--:|--:|---|---|
| 0 | 35 | Harbors | `harbor_2` |
| 1 | 37 | Fishing Villages | `fishing_village_a` |
| 43 | 101 | Underwater Labs | `underwater_lab_a` |
| 776–777 | 147 | `PlaceMonumentsOffshore` — already ported | `oilrig_1`, `oilrig_2` |
| 778 | 149 | Lighthouses | `lighthouse` |

**Only 4 of the 18 `PlaceMonuments` instances place anything at size 1000, and the selection was
already exact for all four.** `placement.rs` had been bit-exact on their draw and score streams for a
month; what was missing was that nothing *ran* it — `monument_terrain::run` did the terrain half from
`landmarks.json` and claimed no prefabs. `monumentstage.rs` is the loading half lifted out of
`worldgen replay` so a chained stage can run the instance instead of scoring a recording of it, and
`monument_terrain/select.rs` is the wiring.

Four things that were not obvious:

1. **A replay is the weaker run.** `Generator::unbounded` exists because a replay stops where the
   capture stopped — orders 35, 37 and 149 all sit exactly on the probe's 2.5 M-draw cap, so every
   pass after it went unexamined and `Attempt::Exhausted` broke the port out of the group loop early.
   Only an unbounded run executes the search the game executed. It agrees.
2. **`PlaceMonumentsRoadside` must not claim.** The registry points it at this stage because the
   *terrain* half is shared; the selection is not. It places nothing at this seed and size, so
   running the wrong algorithm for it would even have produced a plausible count.
3. **The Boat gate is ported** (`boatpath.rs`, `waterlevel.rs`) and closes order 37 at 4500 —
   **18,639/18,639 EXACT**, 25 candidates evaluated and 2 rejected. See PLACEMENT-SPEC. At size 1000
   it is evaluated twice at order 35 and once at 37 and rejects nothing, so the residual there is a
   different term.
4. **`rules_captured` was a constant wearing a predicate's name** — it counted `pathConnects` and
   `environmentVolumes`, which `MonumentDump` walks off the *transform* and therefore writes for
   every prefab regardless of scoping. It read `true` on `1000-12345-all2`, whose every attribute
   array is `null`, and the selection would have run with no decor components and no anchors.
   `monumentdump.rs` now splits `ATTRIBUTE_KEYS` from `TRANSFORM_KEYS`, with a regression test.

## Still open, unchanged by this work

- `procobj-alpha.bin` — the `AddToAlphaMap` transform is captured nowhere. Belongs on `lane-probe`.
- `GenerateDungeonGrid` phase 7 (rail replacement) — unported, and `run` refuses rather than skipping.
- A 4500 leg for both dungeon stages.
- `dungeon.rs` and `worldspacegrid.rs` hold two transcriptions of `WorldSpaceGrid.ClosestGridCell`.
  Unifying them moves code under a green row, so it wants its own change and its own re-score.

## Dungeons — corrections to the superseded 2026-09-02 plan

Folded in from `DUNGEON-PLAN.md` (deleted 2026-12-08). Both stages were ported the same day the plan
was written; the plan's interim "52/54 segments" was the two sign-of-zero misses, closed by the
54/54 above. Three corrections kept because each would cost time to rediscover:

1. **`OrderByDescending` appears twice in `GenerateDungeonBase`, not three times** — the entrance
   pass and the second-end pass. The third is in `GenerateDungeonGrid` (`array5` by `Priority`).
   Counted against the build-287 decompile.
2. **The oracle key in `dungeon.json` is `segments`, not `segmentsTotal`** (the C# field name).
3. **The grid stage has no segment-level oracle.** `dungeon.json`'s `GenerateDungeonGrid` entry
   carries entrances and folders only. The grid port is scored against `prefabs.json`'s `"Dungeon"`
   records, a stronger oracle: prefab id, position, euler rotation and scale per spawn.

`dungeonrules.json` was ~662 MB per capture, ~634 MB of it `$depth` stubs (5,875,260) from the
`prefabAttribute`/`gameManager` back-references in `PrefabRules.Attributes`; fixed at source in
039d01b by dropping them, as `AssetRuleSweep` already did. Size, not loss: no `$budget` marker.
