# `PlaceMonuments` scoring gates

Reference for everything in docs/spec/PORT-SPEC.md §6 step 4 that sits *after* the RNG draw stream:
the candidate score, `GetDistanceInfo`, `CheckPlacement`, and the five terrain/water/volume
gates. `OBB.SqrDistance` is the one piece deliberately not covered here — see docs/spec/GJK-SPEC.md.

Short excerpts are verbatim ILSpy 9.0 output from `RustDedicated_Data/Managed/Assembly-CSharp.dll`
(`OBB` from `Rust.Global.dll`); do not tidy them. Larger bodies are described in prose and pinned
by hash to the decompiled member (`<!-- spec: Assembly/Type#Member @ hash -->`). Operand order and
association are the spec; where a body is described rather than quoted, the port's Rust function
cited beside it is the statement of the exact arithmetic.

## 0. Precision regimes

Everything below is **Mono managed IL** unless a line says otherwise. Per docs/guides/BIT-EXACT-METHOD.md that
means float expressions evaluate in double and round only at a store to a `float` local, a store to
a `float` field, an argument bound to a `float` parameter, or a `float` return.

Four crossings out of that regime, all inside the gate chain:

| site | regime | why it matters |
|---|---|---|
| `OBB.SqrDistance` → `GJK.Distance2` | **Burst AOT**, true f32 | drives the whole score; docs/spec/GJK-SPEC.md |
| `TerrainTopologyMapJobUtil.GetTopologyRadius` via `GetTopologyRadiusJob` | **Burst AOT**, `FloatMode.Deterministic` | reached whenever a `TerrainFilter` has `CheckTopologyRadius > 0` |
| `EnvironmentManager.Check` → `Physics.OverlapBoxNonAlloc` | **native C++** (PhysX) | scene colliders, not reproducible from `monuments.json` |
| `Quaternion.Euler` → `EulerToQuaternion` | **native C++**, true f32 **including libm** | every `DecorRotate`; see below |

`Mathf.Sqrt` is `(float)Math.Sqrt((double)x)` — one rounding. `Mathf.RoundToInt(float)` is
`(int)Math.Round((double)f)`, i.e. **round-half-to-even on the widened value**, not `floor(f+0.5)`.
Both appear in the score.

`EulerToQuaternion` is the subtle one, because the regime reaches inside the maths library:

```cpp
float cX(cos(someEulerAngles.x / 2.0f));   // C++ overload resolution -> cosf, NOT (float)cos(double)
```

`Mathf.Cos` is `(float)Math.Cos((double)f)` and correctly rounded; `cosf` is not, and the ulp
between them surfaces as a 1-ulp `minDistanceDifferentType` that looks like a GJK fault (evidence
file §0). Port the half-angle trig in single precision.

Record `SpawnInfo.rotation` and `.scale` in the score stream and compare them **before** the
distances: the draw stream proves `ApplyDecorComponents` consumed the right randomness, not that it
built the right quaternion, and the world dump keeps only accepted candidates.

## 1. The scoring expression

The attempt loop is `TryFindSpawn`, called from **two** places with different budgets. Do not read
either one as "the" loop.

**Phase A — group scoring.** The outer `k` loop runs `8 + (RelaxationTiers.Length * 8)` times when
any prefab is `Highest` priority and 8 otherwise. Past `k >= 8` it relaxes both minimum distances by
`RelaxationTiers[(k - 8) / 8]`, rebuilds the whole group from scratch (`a.Clear()`), and scores it.
Only `Highest`-priority prefabs get the relaxed distances; the rest take `(float)MinDistance*`
unrelaxed. Every prefab in this phase uses **`PlacementRungs[0]` and 10000 attempts**:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
float relaxation = (flag ? RelaxationTiers[(k - 8) / 8] : 1f);
float num9 = RelaxDistance(MinDistanceSameType, relaxation);
float num10 = RelaxDistance(MinDistanceDifferentType, relaxation);
```

**Phase B — per-prefab rung ladder.** `PlaceRemainingMonuments`, a separate method called *once*
after the group loop has picked its winner, walks the full rung array per still-unplaced prefab and
takes the first rung that succeeds, at **40000 attempts**. Each rung relaxes the two minimum
distances by its own `Spacing` and carries its own `CheckPlacement` gating:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
int num = (int)(GetPriority(prefab) + 1);
int priorityScore = 100000 * num * num * num * num;
PlacementRung[] placementRungs = PlacementRungs;
for (int j = 0; j < placementRungs.Length; j++)
{
    PlacementRung placementRung = placementRungs[j];
    float minDistanceSameType = RelaxDistance(MinDistanceSameType, placementRung.Spacing);
    float minDistanceDifferentType = RelaxDistance(MinDistanceDifferentType, placementRung.Spacing);
    if (TryFindSpawn(prefab, spawns, ref seed, ref pathFinder, ref pathTargets, minDistanceSameType, minDistanceDifferentType, priorityScore, placementRung.MinCorners, placementRung.AllowAdjacentTier, 40000, out var resultSpawn, out var _))
    {
        spawns.Add(resultSpawn);
        break;
    }
}
```

The nine rungs are a static table — `Spacing` 1.0/0.75/0.5 crossed with `MinCorners` 3/2/1, then
looser still:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
new PlacementRung(1f, 3, allowAdjacentTier: false),
new PlacementRung(0.75f, 3, allowAdjacentTier: false),
new PlacementRung(0.5f, 3, allowAdjacentTier: false),
new PlacementRung(1f, 2, allowAdjacentTier: false),
new PlacementRung(0.5f, 2, allowAdjacentTier: false),
new PlacementRung(1f, 1, allowAdjacentTier: false),
new PlacementRung(0.5f, 1, allowAdjacentTier: false),
```

Either way the minimum distances reach `TryFindSpawn` as **floats**. Then `TryFindSpawn`, in attempt order. `priorityScore` is the priority base, `num2` the running best
score for this prefab, `num` the count of accepted candidates, `num4` the candidate's score, `num3`
the filter roll, `num5`/`num7` the same-type and different-type distances divided by the world size.

<!-- spec: Assembly-CSharp/PlaceMonuments#TryFindSpawn @ c729be740f75 -->
Before the loop: `num` is 0, `num2` is `int.MinValue`, and the draw rectangle is
`TerrainMeta.Position` to `Position + Size` in x and z. Each of the `attempts` iterations then runs
these steps in order; any failed test moves on to the next attempt.

1. **Draws.** `SeedRandom.Range` for x, then for z, then `SeedRandom.Value` for the roll `num3` —
   three draws per attempt, always all three. x and z are normalised between the second draw and
   the third.
2. **Filter roll.** The stage's `Filter.GetFactor` at the normalised position, squared; the attempt
   is dropped when the square is strictly below the roll.
3. **Transform.** `pos` is the drawn x/z at the height map's height; `rot` and `scale` start as the
   prefab root's `localRotation`/`localScale`. The undecorated `pos` is kept aside as the dungeon
   reference position, then `ApplyDecorComponents` mutates all three.
4. **Distance reject.** `GetDistanceInfo` (§2) takes the decorated transform and the reference
   position. The attempt is dropped when the same-type minimum is below `minDistanceSameType`, or
   the different-type minimum is below `minDistanceDifferentType`, or — only for a prefab with a
   `DungeonEntrance` — the dungeon-entrance minimum is below that entrance's `MinDistance`.
5. **Score.** `num4` starts at `priorityScore`. For each of the two minima that is not still
   `float.MaxValue`, a term is computed and subtracted under `DistanceMode.Min`, added under
   `Max`, ignored under `Any`; same-type first, then different-type, each against its own mode
   field. The term is the distance over the world size (stored to a `float` local), squared, times
   the priority base, the 1/60 scale and a weight of 2 (same type) or 1 (different type), all in
   one expression handed to `Mathf.RoundToInt`. Exact operand order:
   `worldgen/src/stagekit/monument/score.rs`, `term_287` and `score`.
6. **First gate block**, short-circuiting in this order: `num4` not strictly above `num2`;
   `ApplyTerrainFilters` with **no** global filter; `ApplyTerrainAnchors` with the stage `Filter`
   (it may move `pos`); `CheckPlacement` with the caller's `minCorners` and `allowAdjacentTier`.
7. **Dungeon entrance**, only when the prefab has one. The entrance's world anchor is its baked
   `transform.position` scaled, rotated and offset by the candidate transform. `SnapPosition` snaps
   it, `pos` is shifted by the snap delta, and `IsValidSpawnPosition` on the snapped anchor can
   drop the attempt. The snapped anchor replaces the reference position.
8. **Second gate block**, in order: `ApplyTerrainChecks` with the stage `Filter`,
   `ApplyWaterChecks`, `ApplyEnvironmentVolumeChecks`, then `CheckEnvironmentVolumes` for
   `Underground | TrainTunnels`, which rejects on **true**.
9. **Boat path.** For each `TerrainPathConnect` child of type `Boat`, an undirected path search
   from the connect point to the eight map-edge points; the first one with no route drops the
   attempt. See PORT-SPEC §6 step 4 and "Boat-path check" in §5; five prefabs only.
10. **Accept.** A `SpawnInfo` is filled from the prefab and the final `pos`/`rot`/`scale`, plus the
    dungeon flag and reference position when there is an entrance. It becomes the result, `num2`
    takes `num4`, and `num` is incremented. The loop ends when `num` reaches 8 or when
    `DistanceDifferentType` is `DistanceMode.Any`.

Port: `worldgen/src/stagekit/monument/placement/search.rs`, `try_find_spawn` (batched; gates in
`evaluate.rs` `Search::settle`, reject test in `score.rs` `too_close_at`).

`TryFindSpawn` returns whether anything was accepted, handing back the last accepted `SpawnInfo` as
`resultSpawn` and `num2` as `resultScore`; the caller adds the winner to the spawn list. The group
level:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
int num6 = Mathf.RoundToInt((float)TargetCount * TargetCountWorldSizeMultiplier.Evaluate(World.Size));
```

The winner is chosen **lexicographically** — count of placed `Highest`-priority prefabs first, then
summed score:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
if (!flag2 && (num3 > num5 || (num3 == num5 && num2 > num4)))
{
    num5 = num3;
    num4 = num2;
    GenericsUtil.Swap(ref a, ref b);
}
```

Phase B runs once on the winning list, after the group loop has finished — it is not interleaved
with it:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
PlaceRemainingMonuments(array6, b, ref seed, ref pathFinder, ref pathTargets, num6);
foreach (SpawnInfo item2 in b)
{
    World.AddPrefab("Monument", item2.prefab, item2.position, item2.rotation, item2.scale);
}
```

### What the shape actually is

`probe/MonumentScoreTrace.cs`, `score.rs` and older notes use the build-286 local names:
`num9` = candidate score (now `num4`), `num7` = running best (now `num2`), `num6` = accepted count
(now `num`), `num4` = incremented priority, `num5` = priority base (now `priorityScore`).

- **Per-prefab**: not "the best of 10 000". `num4 <= num2` is checked **before** any gate runs, so a
  candidate that does not beat the current best is discarded without evaluating
  `ApplyTerrainFilters`, `ApplyTerrainAnchors`, `CheckPlacement` or anything after. The result is
  "first strictly-improving candidate that passes", iterated at most 8 times (`num >= 8`) — and
  exactly **once** when `DistanceDifferentType == DistanceMode.Any` (which is `0`, the default).
- **Per-group**: score is the **sum** of the accepted prefabs' scores; both comparisons are strict,
  so a full tie keeps the earlier group.
- **`TargetCount` is a cap, not a quota.** `num6 > 0 && a.Count >= num6` — `TargetCount == 0` gives
  `num6 == 0` and the cap never fires, so every prefab in the folder gets an attempt loop. There is
  no count rule for `TargetCount 0` (PORT-SPEC §4's open question): the check is disabled.
- **Priority**: `Parameters.Priority + 1` when a `PrefabParameters` exists, else 1. Asymmetric — a
  missing component scores as 1, not as `Default + 1` = 3. `MonumentDump.cs` applies that fallback
  when it writes the dump, so `monuments.json`'s `priority` **is** the incremented value and must
  not be incremented again (that multiplies the base by up to 81) — see
  `monumentscore::priority_base` and evidence file §1. Base `100000 * p⁴`: 100 000 / 1 600 000 /
  8 100 000 / 25 600 000 / 62 500 000 for `p` 1…5.
- `num2` starts at `int.MinValue`, so a candidate whose score `DistanceMode.Min` drives to zero or
  below can still be accepted (evidence file §1 has the 286 reading, which rejected it).

### Where a one-ulp difference flips a branch

1. `factor * factor < num3` — the filter roll. Already covered by the draw stream (exact).
2. `distanceInfo.minDistanceSameType < minDistanceSameType` and the `DifferentType` counterpart.
   The left side is `Mathf.Sqrt(GJK result)`. One ulp on the GJK output flips acceptance for any
   candidate sitting on the ring.
3. The two `Mathf.RoundToInt` terms. `num5`/`num7` are `sqrt(sqrDistance) / World.Size`, so the
   product squares a sqrt — **not** the raw squared distance. Do not algebraically simplify; the
   round trip through `Mathf.Sqrt` loses bits and the two differ on real inputs. The whole product
   is an argument to a `float` parameter, so under Mono it evaluates wide and narrows once at the
   call, then `Math.Round` widens again and breaks ties to even. A value landing exactly on `.5` is
   the flip point.
4. `num4 <= num2` is integer, so it is safe *given* the two rounds above.
5. The group comparison is integer. Safe given all of the above.

## 2. `DistanceInfo` / `GetDistanceInfo`

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
private struct DistanceInfo
{
    public float minDistanceSameType;
    public float maxDistanceSameType;
    public float minDistanceDifferentType;
    public float maxDistanceDifferentType;
    public float minDistanceDungeonEntrance;
    public float maxDistanceDungeonEntrance;
}

public enum DistanceMode { Any, Min, Max }
```

Instance fields that select the mode (scene-serialised, in `stages.json`):

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
[FormerlySerializedAs("MinDistance")]
public int MinDistanceSameType = 500;

public int MinDistanceDifferentType;

[Tooltip("Distance to monuments of the same type")]
public DistanceMode DistanceSameType = DistanceMode.Max;

[Tooltip("Distance to monuments of a different type")]
public DistanceMode DistanceDifferentType;
```

`DistanceDifferentType` has no initialiser, so it is `DistanceMode.Any`. These are the raw
serialised values; both phases above pass them through `RelaxDistance` before the gate sees them.

<!-- spec: Assembly-CSharp/PlaceMonuments#GetDistanceInfo @ 4f9675276bdc -->
`GetDistanceInfo(spawns, prefab, monumentPos, monumentRot, monumentScale, dungeonPos)` accumulates
**squared** distances into the six fields and roots them at the end:

1. The three `min*` fields start at `float.MaxValue`, the three `max*` fields at `float.MinValue`.
2. The candidate's `OBB` is built once, with the four-argument (scaled) constructor, from the
   candidate transform and `prefab.Component.Bounds`.
3. If `spawns` is non-null, first pass over it: each spawn gets its own scaled `OBB`, and the
   squared distance is taken **with the spawn's box as receiver and the candidate's as argument**.
   It updates the same-type pair when the two prefabs' `Folder` strings are equal, the
   different-type pair otherwise.
4. Second pass over `spawns`: for each spawn flagged `dungeonEntrance`, the squared length of its
   `dungeonEntrancePos` minus `dungeonPos` updates the dungeon-entrance pair.
5. If `TerrainMeta.Path` is non-null: every `MonumentInfo` in `Path.Monuments` contributes
   `monument.SqrDistance(candidate box)` to the **different-type** pair regardless of folder, and
   every `DungeonGridInfo` in `Path.DungeonGridEntrances` contributes its `SqrDistance(dungeonPos)`
   to the dungeon-entrance pair.
6. Each of the six fields is replaced by its `Mathf.Sqrt` unless it still equals its sentinel
   exactly.

Every update is a strict comparison (below the running minimum, above the running maximum), so a
tie keeps the earlier value. Port: `worldgen/src/stagekit/monument/distanceinfo.rs`,
`get_distance_info` — it keeps only the three minima and adds bounding-sphere pruning and an early
reject that do not change the result.

Notes:

- The three `max*` fields are computed and **never read** by `Process`; they cannot affect output.
- **Operand order is load-bearing.** `new OBB(spawn…).SqrDistance(oBB)` puts the *already-placed*
  monument as the GJK receiver `a` and the *candidate* as `b`. `GJK.Distance2` seeds its simplex
  with `support(A, +up) - support(B, -up)` and is not bit-symmetric. Same for
  `monument.SqrDistance(oBB)`, which is `obbBounds.SqrDistance(obb)` — receiver is the placed
  monument again.
- `MonumentInfo.obbBounds` is built in `Awake` with the **three-argument** ctor, i.e. **no scale**:
  `new OBB(transform.position, transform.rotation, Bounds)`, `extents = bounds.extents`. The
  candidate's OBB uses the four-argument ctor with scale. Two different constructors on the two
  sides of the same distance call.
- `spawn.prefab.Folder == prefab.Folder` is an ordinal string compare on
  `Path.GetDirectoryName(name)` — Windows backslashes in the trace dumps
  (`assets\bundled\prefabs\autospawn\mountain`). Same-type means *same folder*, not same prefab.
- `TerrainMeta.Path.Monuments` is **cross-stage state**: every monument placed by every earlier
  `PlaceMonuments` instance (and by `PlaceMonument`, `PlaceMonumentsRailside`) is in it, and each
  contributes to `minDistanceDifferentType`. The per-stage RNG independence noted in PORT-SPEC does
  **not** extend to the score. A snapshot of the monument list at stage entry is a required input.
- A `MonumentInfo` only enters that list if `!DeepSeaManager.IsInsideDeepSea(transform.position)`.
- `float.MaxValue`/`float.MinValue` sentinels survive the sqrt pass by exact `!=`; the empty case
  therefore compares `float.MaxValue < MinDistanceSameType`, which is false, i.e. passes.

## 3. `MonumentInfo.CheckPlacement`

<!-- spec: Assembly-CSharp/MonumentInfo#CheckPlacement,TierToMask @ a869cb7231b8 -->
`CheckPlacement(pos, rot, scale, minCorners = 3, allowAdjacentTier = false)`:

1. Builds the candidate's `OBB` with the four-argument (scaled) constructor from `pos`, `scale`,
   `rot` and the monument's `Bounds`.
2. Takes four `OBB.GetPoint` corners at `y = 0`, with `(x, z)` in the order `(-1,-1)`, `(-1,1)`, `(1,-1)`, `(1,1)`.
3. Reads `TerrainMeta.TopologyMap.GetTopology` at each corner (world-position overload).
4. Picks the tier mask: `TierToMaskWithNeighbours(Tier)` when `allowAdjacentTier`, else
   `TierToMask(Tier)`.
5. Counts the corners whose topology shares any bit with the mask. Fewer than `minCorners` fails.
6. Looks for a `WaterBody` among the monument's children. None, or one whose `Type` is not `Lake`,
   passes.
7. With a lake: fails when `pos.y` plus the body's `MinWaterLevel()` is strictly below 1, passes
   otherwise.

`TierToMask` maps each `MonumentTier` flag to one topology bit and ORs them: `Tier0` → `0x4000000`,
`Tier1` → `0x8000000`, `Tier2` → `0x10000000`. No tier flag gives mask `0`.

Port: `worldgen/src/stagekit/monument/checkplacement.rs` — `check_placement_with` (corner half in
`corner_topology`), `tier_to_mask`, `tier_to_mask_with_neighbours`.

Supporting bodies. These live in three different types, so they are given separately — `GetPoint`
is `OBB`'s, not the topology map's, and `Index` is inherited from `TerrainMap`:

<!-- spec: Rust.Global/OBB -->
```csharp
public Vector3 GetPoint(float x, float y, float z)
{
    return position + x * extents.x * right + y * extents.y * up + z * extents.z * forward;
}
```

<!-- spec: Assembly-CSharp/TerrainTopologyMap#GetTopology @ 23021a796402 -->
`TerrainTopologyMap.GetTopology` is an overload chain (the tag pins every overload, including the
mask and radius ones). The world-position form normalises `x` and `z` through
`TerrainMeta.NormalizeX`/`NormalizeZ` into `float` locals; the normalised form maps each through
`Index`; the integer form reads the cell at row `z`, column `x` of the row-major `res`-wide array
and returns its raw bitmask. No interpolation, and no clamping beyond `Index`'s. Port:
`worldgen/src/terrain/sample/maps.rs`, `Sampler::get_topology` and `get_topology_norm`; `Index` is
`index` in `worldgen/src/terrain/sample/coords.rs`.

<!-- spec: Assembly-CSharp/TerrainMap -->
```csharp
public int Index(float normalized)
{
    int num = (int)(normalized * (float)res);
    if (num >= 0)
    {
        if (num <= res - 1)
        {
            return num;
        }
        return res - 1;
    }
    return 0;
}
```

<!-- spec: Assembly-CSharp/WaterBody#MinWaterLevel @ 1d89eaeab805 -->
`WaterBody.MinWaterLevel()` starts from the water body's own world `y`. With a null or empty
`Triggers` array that is the result. Otherwise it is lowered to the smallest top face
(`bounds.max.y`) among the non-null trigger colliders, so the result is never above the body's own
`y`. Not ported: the value is captured per prefab and carried as `LakeWaterBody::min_water_level`
in `worldgen/src/stagekit/monument/checkplacement.rs`.

Notes:

- Corner order is `(-1,0,-1) (-1,0,1) (1,0,-1) (1,0,1)` — the *second* and *third* are swapped
  relative to the `(−,−) (+,−) (−,+) (+,+)` order used in `EnvironmentVolumeEx`. Irrelevant to the
  count, but keep it if you mirror the sequence.
- `y = 0f` kills the `up` term exactly. `x`/`z` are `±1f`, so `x * extents.x` is exact; the only
  rounding is the three Vector3 adds, which round per component at the field store — association is
  `((position + rx) + uy) + fz`, matching GJK-SPEC's corner rule.
- **At least `minCorners` of the 4 corners must match**, where `minCorners` defaults to 3 but is 3, 2 or 1 depending on which
  placement rung the caller is on (§1). With `Tier = (MonumentTier)(-1)` (the default) the mask is `0x1C000000`, so
  a corner passes if it carries any of Tier0/1/2 topology. **`Tier == 0` makes the mask `0` and
  `CheckPlacement` always false** — check the dump before assuming a prefab can ever place.
- `Index` truncates toward zero after a float multiply; `normalized * (float)res` is a
  double-widened product narrowed at the `int` cast's operand. `res` here is the **alphamap**
  resolution (`terrainData.alphamapResolution`), not the height-map side res.
- The `WaterBody` branch needs a component **not in `monuments.json`**, and `MinWaterLevel` reads
  `Collider.bounds` (Unity native, live scene only). With no `WaterBody` child or `Type != Lake` it
  is constant `true`; capture a per-prefab `{hasLakeWaterBody, minWaterLevel}` pair rather than
  reproducing it.

## 4. The five gates

All are `Prefab` methods that resolve a `PrefabAttribute` array from `Attribute.FindAll<T>(ID)` and
forward to a `Transform` extension. The arrays are `null`-on-first-use caches; `FindAll` returns an
empty array when the prefab has none, and every gate then returns `true` on `Length == 0`.

<!-- spec: Assembly-CSharp/Prefab -->
```csharp
public bool ApplyTerrainFilters(Vector3 pos, Quaternion rot, Vector3 scale, SpawnFilter filter = null)
{
    if (cachedTerrainFilters == null) { cachedTerrainFilters = Attribute.FindAll<TerrainFilter>(ID); }
    return Object.transform.ApplyTerrainFilters(cachedTerrainFilters, pos, rot, scale, filter);
}
```
(`ApplyTerrainChecks`, `ApplyWaterChecks`, `ApplyEnvironmentVolumeChecks` are identical in shape.)

Note `Process` calls `ApplyTerrainFilters(pos, rot, scale)` with **no** global filter (the optional
parameter defaults to `null`), but `ApplyTerrainChecks(pos, rot, scale, Filter)` **with** it.

### 4a. `TerrainFilterEx.ApplyTerrainFilters` — runs *before* the anchors

<!-- spec: Assembly-CSharp/TerrainFilterEx -->
```csharp
public static bool ApplyTerrainFilters(this Transform transform, TerrainFilter[] filters, Vector3 pos, Quaternion rot, Vector3 scale, SpawnFilter globalFilter = null)
{
    if (filters.Length == 0) { return true; }
    foreach (TerrainFilter terrainFilter in filters)
    {
        Vector3 vector = Vector3.Scale(terrainFilter.worldPosition, scale);
        vector = rot * vector;
        Vector3 vector2 = pos + vector;
        if (globalFilter != null && globalFilter.GetFactor(vector2) == 0f) { return false; }
        if (!terrainFilter.Check(vector2)) { return false; }
    }
    return true;
}
```

<!-- spec: Assembly-CSharp/TerrainFilter#Filter,CheckPlacementMap,CheckTerrainBounds,CheckTopologyRadius,Check @ 6c81ab6a7aab -->
`TerrainFilter` is a `PrefabAttribute` with four serialised fields: a `SpawnFilter` `Filter`,
`CheckPlacementMap` (default `true`), `CheckTerrainBounds` (default `false`) and
`CheckTopologyRadius` (default `0`). `Check(pos)` first fails when `CheckTerrainBounds` is set and
`TerrainMeta.OutOfBounds(pos)`; the bounds test is skipped entirely when the flag is clear. It then
passes iff the filter's own `GetFactor`, given `pos` and the placement-map and topology-radius
settings, is strictly positive. Port: `worldgen/src/prefab/terrain_checks.rs`,
`TerrainFilter::check` (bounds test in `out_of_bounds`).

- `worldPosition` is the attribute's `transform.position` **captured at prefab bake time**, i.e. the
  prefab-local offset in world units. It is scaled, then rotated — `rot * Scale(wp, scale)`, no
  translation by the prefab root. Same pattern in every gate below.
- Unlike `TerrainCheck`/`WaterCheck` there is **no `Rotate` flag**: filters always rotate.
- `CheckTopologyRadius > 0` routes `SpawnFilter.GetFactor` into `TerrainTopologyMap.GetTopology(normX, normZ, radius)`, which is a **Burst** job (§4f). Everything else here is Mono.

### 4b. `TerrainCheckEx.ApplyTerrainChecks`

<!-- spec: Assembly-CSharp/TerrainCheckEx -->
```csharp
public static bool ApplyTerrainChecks(this Transform transform, TerrainCheck[] anchors, Vector3 pos, Quaternion rot, Vector3 scale, SpawnFilter filter = null)
{
    if (anchors.Length == 0) { return true; }
    foreach (TerrainCheck terrainCheck in anchors)
    {
        Vector3 vector = Vector3.Scale(terrainCheck.worldPosition, scale);
        if (terrainCheck.Rotate) { vector = rot * vector; }
        Vector3 vector2 = pos + vector;
        if (filter != null && filter.GetFactor(vector2) == 0f) { return false; }
        if (!terrainCheck.Check(vector2)) { return false; }
    }
    return true;
}
```

<!-- spec: Assembly-CSharp/TerrainCheck#Rotate,Extents,Check @ 4085eb5c2407 -->
`TerrainCheck` is a `PrefabAttribute` with two serialised fields: `Rotate` (default `true`) and
`Extents` (default `1`). `Check(pos)` samples `TerrainMeta.HeightMap.GetHeight(pos)` and forms a
vertical band of `Extents` either side of `pos.y`. It fails when the band's lower edge is strictly
above the terrain, then when its upper edge is strictly below it, and passes otherwise — terrain
exactly on either edge passes.

Both band edges are stored to `float` **locals** before they are compared — both narrow.
`GetHeight` is already exact in the port. The two strict comparisons are the flip-sensitive pair: a
monument sitting exactly `Extents` above the terrain is on the boundary. Port:
`worldgen/src/prefab/terrain_checks.rs`, `TerrainCheck::check`.

### 4c. `WaterCheckEx.ApplyWaterChecks`

<!-- spec: Assembly-CSharp/WaterCheckEx -->
```csharp
public static bool ApplyWaterChecks(this Transform transform, WaterCheck[] anchors, Vector3 pos, Quaternion rot, Vector3 scale)
{
    if (anchors.Length == 0) { return true; }
    foreach (WaterCheck obj in anchors)
    {
        Vector3 vector = Vector3.Scale(obj.worldPosition, scale);
        if (obj.Rotate) { vector = rot * vector; }
        Vector3 pos2 = pos + vector;
        if (!obj.Check(pos2)) { return false; }
    }
    return true;
}

```

<!-- spec: Assembly-CSharp/WaterCheck -->
```csharp
public class WaterCheck : PrefabAttribute
{
    public bool Rotate = true;

    public bool Check(Vector3 pos)
    {
        return pos.y <= WaterLevel.GetWaterSurface(pos, waves: false, volumes: false);
    }
```

(`OnDrawGizmosSelected` sits between the field and `Check` in the shipped type; it is editor-only.)

`GetWaterSurface` → `GetWaterInfo(pos, false, false).surfaceLevel`. With `volumes: false` and no
`WaterSystem.Collision` during worldgen, everything in `GetWaterInfo` except `num` is dead and the
result reduces to `GetWaterLevel(pos, false)`.

<!-- spec: Assembly-CSharp/WaterLevel#GetWaterLevel @ 9462c50837d6 -->
`WaterLevel.GetWaterLevel(pos, waves)`:

1. `waves` is forced false when there is no `WaterSystem.Instance`. It is false at every worldgen
   call site anyway, so both `OceanSimulation` terms (the simulation's max level added to the
   threshold, its height at `pos` added to the ocean level) are dead here.
2. The base level is `TerrainMeta.WaterMap.GetHeight(pos)`, or `TerrainMeta.Position.y` when there
   is no water map.
3. The ocean clause fires when the base level is strictly below `WaterSystem.OceanLevel` **and**
   the topology cell at the normalised position carries any bit of mask `384` (a missing topology
   map counts as carrying it). The result is then the larger of the base level and the ocean level.
4. Otherwise the base level is returned unchanged.

Port: `worldgen/src/terrain/waterlevel.rs`, `level` (water-map sample in `map_height`).

`384` = `0x180` = topology bits 7|8 (Ocean|Oceanside in `TerrainTopology`). Needs the **water map**
in the snapshot, which `TerrainWaterMap.GetHeight` samples with the same bilinear as the height map.
The `pos.y <= surface` comparison is the flip point.

### 4d. `EnvironmentVolumeCheckEx.ApplyEnvironmentVolumeChecks`

<!-- spec: Assembly-CSharp/EnvironmentVolumeCheckEx -->
```csharp
public static bool ApplyEnvironmentVolumeChecks(this Transform transform, EnvironmentVolumeCheck[] anchors, Vector3 pos, Quaternion rot, Vector3 scale)
{
    if (anchors.Length == 0) { return true; }
    foreach (EnvironmentVolumeCheck environmentVolumeCheck in anchors)
    {
        Vector3 a = environmentVolumeCheck.worldPosition + environmentVolumeCheck.worldRotation * environmentVolumeCheck.Center;
        Vector3 vector = rot * Vector3.Scale(a, scale);
        OBB obb = new OBB(pos + vector, Vector3.Scale(environmentVolumeCheck.Size, scale), rot);
        if (!environmentVolumeCheck.Check(obb)) { return false; }
    }
    return true;
}

```

<!-- spec: Assembly-CSharp/EnvironmentVolumeCheck -->
```csharp
public class EnvironmentVolumeCheck : PrefabAttribute
{
    [InspectorFlags]
    public EnvironmentType Type = EnvironmentType.Underground | EnvironmentType.TrainTunnels;

    public Vector3 Center = Vector3.zero;

    public Vector3 Size = Vector3.one;

    public bool Check(OBB obb)
    {
        return !EnvironmentManager.Check(obb, Type);
    }
```

(`OnDrawGizmosSelected` sits between `Size` and `Check` in the shipped type; it is editor-only.)

The three-argument `OBB` ctor takes a **full size** and halves it:

<!-- spec: Rust.Global/OBB -->
```csharp
public OBB(Vector3 position, Vector3 size, Quaternion rotation)
{
    this.rotation = rotation;
    this.position = position;
    extents = size * 0.5f;
    forward = rotation * Vector3.forward;
    right = rotation * Vector3.right;
    up = rotation * Vector3.up;
    reject = extents.sqrMagnitude;
}
```

Note the scale is applied to `a` *after* `worldRotation` has already rotated `Center` — not a
composed transform. Port it as written.

### 4e. `Prefab.CheckEnvironmentVolumes` — the fourth call, and the one PORT-SPEC omits

`Process` calls this in addition to `ApplyEnvironmentVolumeChecks`, with inverted polarity
(`|| prefab.CheckEnvironmentVolumes(...)` — true means reject):

<!-- spec: Assembly-CSharp/EnvironmentVolumeEx -->
```csharp
public static bool CheckEnvironmentVolumes(this Transform transform, Vector3 pos, Quaternion rot, Vector3 scale, EnvironmentType type)
{
    List<EnvironmentVolume> obj = Pool.Get<List<EnvironmentVolume>>();
    transform.GetComponentsInChildren(includeInactive: true, obj);
    for (int i = 0; i < obj.Count; i++)
    {
        EnvironmentVolume environmentVolume = obj[i];
        OBB obb = new OBB(environmentVolume.transform, new Bounds(environmentVolume.Center, environmentVolume.Size));
        obb.Transform(pos, scale, rot);
        if (EnvironmentManager.Check(obb, type)) { Pool.FreeUnmanaged(ref obj); return true; }
    }
    Pool.FreeUnmanaged(ref obj);
    return false;
}
```

This reads `EnvironmentVolume` **components on the GameObject hierarchy**, not `PrefabAttribute`s —
a different capture path from the other four, and it is **not in `monuments.json`**. Also note
`OBB.Transform` composes the rotation and scales the extents but leaves `forward`/`right`/`up`
stale:

<!-- spec: Rust.Global/OBB -->
```csharp
public void Transform(Vector3 position, Vector3 scale, Quaternion rotation)
{
    this.rotation *= rotation;
    this.position = position + rotation * Vector3.Scale(scale, this.position);
    extents = Vector3.Scale(scale, extents);
}
```

Harmless here because `EnvironmentManager.Check` reads only `position`, `extents`, `rotation` — but
do not reuse a `Transform`ed OBB for GJK.

`EnvironmentManager.Check` is a **PhysX overlap query** against live scene colliders:

<!-- spec: Assembly-CSharp/EnvironmentManager -->
```csharp
public static bool Check(OBB obb, EnvironmentType type)
{
    int mask = GamePhysics.HandleIgnoreCollision(obb.position, 262144);
    int num = Physics.OverlapBoxNonAlloc(obb.position, obb.extents, check_colliderBuffer, obb.rotation, mask, QueryTriggerInteraction.Collide);
    for (int i = 0; i < num; i++)
    {
        if (check_colliderBuffer[i].TryGetComponent<EnvironmentVolume>(out var component) && (component.Type & type) != 0) { return true; }
    }
    return false;
}
```

Layer `262144` is `1 << 18`. Nothing in the port can reproduce this from a map snapshot.

"No `EnvironmentVolume` colliders exist before a dungeon/tunnel stage runs" is **false** —
`landmarks.json`'s `environmentVolumesInWorld` is ~3,650 at orders 13-19 (evidence file §4e). Those
orders replay bit-exact with the gate stubbed, so it is constant-false *there* by data, not by
structure: a per-order measurement that expires. Any new order needs its own evidence before the
stub is safe; the observable is the score stream, which a biting gate would truncate.

### 4f. `SpawnFilter.GetFactor` and the Burst topology-radius path

Already ported (`prefab/spawnfilter.rs`); reproduced for the radius branch only.

<!-- spec: Assembly-CSharp/SpawnFilter -->
```csharp
int num = ((checkTopologyRadius > 0f)
    ? TerrainMeta.TopologyMap.GetTopology(normX, normZ, checkTopologyRadius)
    : TerrainMeta.TopologyMap.GetTopology(normX, normZ));
```

<!-- spec: Assembly-CSharp/TerrainTopologyMap -->
```csharp
public int GetTopology(float normX, float normZ, float radius)
{
    return GetTopologyJob(normX, normZ, radius);
}

public int GetTopologyJob(float normX, float normZ, float radius)
{
    float num = TerrainMeta.OneOverSize.x * radius;
    int x_mid = Index(normX);
    int z_mid = Index(normZ);
    int x_min = Index(normX - num);
    int x_max = Index(normX + num);
    int z_min = Index(normZ - num);
    int z_max = Index(normZ + num);
```

The remainder fills a `GetTopologyRadiusJob` and runs it through `IJobExtensions.RunByRef`.

<!-- spec: Assembly-CSharp/TerrainTopologyMapJobUtil#GetTopologyRadius @ 9493fe115412 -->
`TerrainTopologyMapJobUtil.GetTopologyRadius` takes the map, its `res`, the radius, and the six
cell indices computed above, and returns an OR of topology cells:

1. The limit is the radius squared, held as a float.
2. It walks rows `z_min..=z_max` outer and columns `x_min..=x_max` inner, both ends inclusive.
3. Per cell the squared cell offset from `(x_mid, z_mid)` is summed **in integers**, converted to
   float once, and compared with the limit.
4. The cell is ORed in unless that sum is strictly greater than the limit. The test is written as a
   negated greater-than, so a NaN radius admits every cell.

There is no early exit and no bounds check beyond the `Index` clamps already applied to the six
arguments. Port: `worldgen/src/terrain/sample/topology.rs`, `topology_disc_walk` (the non-finite
branch is the literal walk; the other is a row-span rewrite of the same predicate), reached through
`get_topology_radius_norm`.

The `Index` bounds are computed in **Mono** (widened), the disc test runs in **Burst** (f32). The
bug PORT-SPEC already records — a squared distance in *cells* compared against a radius in *metres*
— is visible here: the limit is in metres², the integer offset sum in cells². At side res 2048
the test is a no-op over its bounding box, so the result is the OR over the whole
`[x_min,x_max]×[z_min,z_max]` rectangle.

### 4g. `TerrainPlacement`

Read by `ApplyTerrainPlacements`, which `PlaceMonuments.Process` **never calls** — it runs later,
from the placed object's own `ProceduralObject.Process()` tier (PORT-SPEC §2), and *writes* the
maps rather than gating placement. An abstract `PrefabAttribute` carrying `size`/`extents`/`offset`,
six `bool`/mask toggles (`HeightMap`, `AlphaMap`, `WaterMap`, `SplatMask`, `BiomeMask`, `TopologyMask`) and eight
`Texture2DRef` stamps (`heightmap`, `splatmap0/1`, `alphamap`, `biomemap`, `topologymap`,
`watermap`, `blendmap`). `Apply(localToWorld, worldToLocal)` dispatches to six abstract
`Apply*` overridden by the concrete subclasses. **Nothing in the placement decision reads it.**

## 5. Port order

Independent units, cheapest first. A monument capture holds draw and score streams per order
(`monument-draws-NNN.bin`, `monument-scores-NNN.bin`), one input snapshot per order (incl.
`placement.bin`, `landmarks.json`) and `monuments.json`; placed `Monument` entries come from the
world dump's `prefabs.json` in a separate run, since a monument capture is killed before the dump.

**Orders 13, 15, 17 and 19 are bit-exact** (measured on the pre-25675327 `traces/4500-1337-*`
corpus, as are all order numbers below), so 1 and 3-5 are done. What remains is what the corpus
cannot reach.

| # | piece | status |
|---|---|---|
| 1 | `MonumentInfo.CheckPlacement` topology half + `OBB.GetPoint` | ported (`checkplacement.rs`) but **never decisive**: forcing it to pass changes no score at 13/15/17/19, so it is untested, not verified. Needs a prefab whose corners can actually fail |
| 2 | `TerrainCheck`, `TerrainFilter` gate bodies | ported and exact (`prefab/terrain_checks.rs`); decisive at orders 35-41. `WaterCheck` stays unported — unreachable, see the survey below |
| 3 | `GetDistanceInfo` **structure** (folder partition, sentinels, sqrt pass, min/max bookkeeping) | ported and exact (`distanceinfo.rs`) |
| 4 | the score (`num4`/`num2`, 286: `num9`/`num7`) and the group swap | ported and exact (`monumentscore.rs`, `placement.rs`) — 1,796 scored candidates match field for field |
| 5 | `GetDistanceInfo` **numerics** (`Mathf.Sqrt`, `RoundToInt`) | ported and exact; GJK is 140,000/140,000, see GJK-SPEC |
| 6 | `CheckPlacement`'s `WaterBody` branch, `ApplyEnvironmentVolumeChecks`, `CheckEnvironmentVolumes` | unported, stubbed; constant-false at 13-19 **by data, not structure** (§4e). Needs `{hasLakeWaterBody, minWaterLevel}` per prefab, the `EnvironmentVolume` children, and the PhysX overlap. Prime suspect for the size-1000 residual at 35/37 |
| 7 | `GetTopologyRadius` (Burst) | unported. Reachable only through a `TerrainFilter` with `CheckTopologyRadius > 0`; blocked on 2 |

The remaining blockers are all the same shape: **a prefab the corpus does not contain.** Nothing
here is blocked on reading more code.

### Which prefab carries what — the asset survey

`probe-run.ps1 -MonumentSurvey` dumps every monument prefab with its rule arrays resolved
(`traces/1000-12345-survey/`, all **82** prefabs):

| gate | prefabs | where |
|---|--:|---|
| `terrainFilters` | 19 | harbor, fishing_village, military_bases, arctic_bases, large/excavator_1, medium (5), small/stables |
| `terrainChecks` | 19 | harbor, fishing_village, large/military_tunnel_1, tunnel-entrance (4), cave (7), lighthouse |
| `environmentVolumeChecks` | 4 | `monument/underwater_lab/underwater_lab_{a,b,c,d}` — **the only ones in the game** |
| `waterChecks` | **0** | nothing, anywhere |

- **`ApplyWaterChecks` is unreachable.** No prefab carries one, so it stays unported — but keep
  counting it, because an update can add one.
- **`GetTopologyRadius` has exactly one caller in the game**: `CheckTopologyRadius` is `0.0` on 415
  of 416 filters, and `115.0` on the one attached to `monument/medium/apartments_complex_1`
  (order 43). That single prefab is the entire test surface for row 7.
- **`CheckTerrainBounds` is true on two prefabs**, `harbor_1` and `harbor_2` (order 35).

### Status at size 4500 (seed 1337)

Draws and scores are **exact** at orders 35 (harbor), 37 (fishing_village), 39 (military_bases),
41 (arctic_bases) and 45 (tunnel-entrance); order 11 (mountain) places nothing
(`MinWorldSize` 5000 > 4500), a free negative test. Per-order counts and the before/after history are in evidence file §5.

### `MonumentInfo.DungeonEntrance`

`FieldWalker` stubs any `UnityEngine.Object` to a `$ref`, so this needs explicit capture. Sixteen
prefabs carry one — the three harbours, nine large/medium monuments and the four `entrance_bunker`s
— and it enters the loop four times:

- a **third clause on the reject test**, `minDistanceDungeonEntrance < dungeonEntrance.MinDistance`
  (`MinDistance` is the computed `CellSize * 2.5f`, so the probe resolves it);
- a snap of the accepted position onto the link grid (`SnapPosition`: round x and z, **ceil** y);
- re-pointing the dungeon reference position `GetDistanceInfo` scores the next candidate against;
- `IsValidSpawnPosition`, below.

`MonumentDump` resolves the five scalars beside `waterBody`. Do not raise `RuleDepth` to follow the
reference instead — that is orders of magnitude slower (evidence file §5).

### `IsValidSpawnPosition`

Run on the *snapped* anchor right after `SnapPosition` and before the second gate block (paraphrased,
untagged):

```csharp
OBB bounds = GetComponentInChildren<DungeonVolume>().GetBounds(position, Quaternion.identity);
Vector3 vector = WorldSpaceGrid.ClosestGridCell(bounds.position, TerrainMeta.Size.x, CellSize,
                                                WorldSpaceGrid.RoundingMode.Down);
Vector3 vector2 = bounds.position - vector;
return Mathf.Abs(vector2.x) > 3f || Mathf.Abs(vector2.z) > 3f;
```

It needs **no dungeon-grid state**: `ClosestGridCell` is a closed-form lattice — `CalculateCellCount`
floors `max(size, 1000) / CellSize` (20 at 4500/216), the nodes sit at `(k - (count/2 - 0.5)) *
CellSize`, and the test rejects a monument whose volume centre falls within 3 m of a node in **both**
axes. `GenerateDungeonGrid` never runs before order 35 and nothing it produces is read here.

The one uncaptured input is the `DungeonVolume` offset, `localRotation * bounds.center +
localPosition` — the dump carries no volume. The port takes it as **zero**; that is measured, not
assumed (evidence file §5: it reproduces the one boundary rejection and no other).

### Boat-path check — ported

After the second gate block, `Process` walks the prefab's `TerrainPathConnect` children, and for
every one of `InfrastructureType.Boat` it runs `PathFinder.FindPathUndirected` over
`TerrainPath.CreateBoatCostmap(4f)` from the connect point to the eight map-edge points. **No route,
no placement.** Ported in `worldgen/src/boatpath.rs`. No `fishing_village` prefab carries a
`DungeonGridInfo`, so this — not `IsValidSpawnPosition` — is the order-37 gate.

Not obvious from the call site:

- **`pathFinder` is a `ref` parameter threaded through the whole stage**, so one costmap serves
  every candidate and is built at the *first* one to reach the gate. Sixteen of the eighteen folders
  carry no Boat connect and never build one.
- **`WaterLevel.GetOverallWaterDepth` reduces to `max(0, waterLevel - terrainHeight)`** with waves
  and volumes off, and `GetWaterLevel`'s ocean clause lifts a below-zero water map to
  `WaterSystem.OceanLevel` (0 during generation) wherever the topology says `Ocean | Oceanside`.
  Without that clause the ocean reads as dry and every candidate is rejected — which looks exactly
  like a gate that works.

**Report `evaluated`, not just `rejected`.** A gate that rejects nothing and a gate that never runs
produce the same score stream. At size 1000 this one is reached twice at order 35 and once at 37 and
rejects nothing either time, so the size-1000 residual there is a *different* term — an acceptance
disagreement (the port accepts what the game rejects), i.e. row 6.

### Decor components

`DecorSwim`, `DecorTransform` and `DecorAlign` are ported (`prefab/decor_component.rs`,
`unity/lookrotation.rs`); none draws RNG, so the draw stream cannot see them.

- `DecorSwim`: `pos.y = WaterLevel.GetWaterSurface(pos, false, false)`, then `pos.y = 0` when that
  is within 1m of `TerrainMeta.Position.y`.
- Managed `Vector3.Cross` and `Vector3.Lerp` evaluate in f64 and narrow at the store; spelling them in
  f32 is one ulp out. The regime boundary runs through the middle of a single
  `LookRotationForcedUp` call — see docs/spec/NATIVE-READING.md.

Failure signatures while porting them are in evidence file §5.

### Gotchas

- **A draw stream can be 100% exact while scoring is 0%.** Everything after the three draws is
  deterministic and draws nothing. The draw stream tests the candidate generator; only the score
  stream tests what follows.
- **A stream sitting exactly on its capture cap is a prefix, not the stage.** `probe-run.ps1` flags
  it; raise `-MonumentLimit` (order 45 needs ~2M draws).

### What a single boot can and cannot capture

Stages are verified from their input snapshot, not from a chain, so porting stage N does not require
porting 1..N-1. `StageScope` takes a comma list, `MAPX_SNAPSHOT` takes one `PlaceMonuments@order`
per stage, and the `MAPX_MONUMENT_SCORE` cap is per stage, so **one boot captures many stages** —
strictly cheaper than one-stage runs, since every boot pays the erosion prefix. Budget ~210 MB of
snapshot per order at size 4500.

Two stages are outside that fan-out:

- **`PlaceMonumentsRoadside` (73) and `PlaceMonumentsOffshore` (145) are separate ports.** Both
  declare their own `Process`, so `MonumentScoreTrace`'s transpiler — which targets
  `PlaceMonuments.Process(uint)` — cannot reach them, and their dumped fields are a different
  algorithm (`RoadType`; `MinDistanceFromTerrain`/`DistanceBetweenMonuments`). `StageScope`'s exact
  `stage != "PlaceMonuments"` match is correct: widening it would emit a draw stream with no scores.
- **Order 43 (Main Monuments) cannot be scoped at all.** Its `ResourceFolder` is the literal string
  `monument/xlarge,monument/large,monument/medium,monument/small` — commas *inside* the value, which
  `MAPX_MONUMENT_FOLDER` splits on, so `_folders.Contains(folder)` can never match. This blocks row 7:
  order 43 is the only stage that reaches `apartments_complex_1`, the sole `CheckTopologyRadius`
  caller in the game. Needs a separator that cannot occur in a folder name before that row is
  attackable.

`monument/underwater_lab` (order 99) is the only way to reach `ApplyEnvironmentVolumeChecks`, and
needs the PhysX overlap, so leave it last.

## 6. Corrections to PORT-SPEC §6 step 4

- "keeping the best scoring candidate per prefab" — not the maximum over 10 000 attempts. `num4 <= num2`
  precedes every gate, and the loop exits after 8 accepted candidates or after the **first** one when
  `DistanceDifferentType == DistanceMode.Any` (the enum's zero value / serialised default).
- `TargetCount 0` is not an unresolved count rule (PORT-SPEC §4): `num6 > 0` disables the cap.
- "any one [instance] can be attacked in isolation given a snapshot of its input" holds for the RNG
  stream, but `GetDistanceInfo` reads `TerrainMeta.Path.Monuments` and `.DungeonGridEntrances`,
  which accumulate across all earlier stages. The snapshot must include that list.
- The "still unported" list omits `Prefab.CheckEnvironmentVolumes` (the fourth call in the same
  condition), which reads `EnvironmentVolume` **components**, not `PrefabAttribute`s, and is not in
  `monuments.json`. `CheckPlacement`'s `WaterBody`/`MinWaterLevel` branch is the same kind of gap.
