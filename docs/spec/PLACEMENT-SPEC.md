# `PlaceMonuments` scoring gates

Reference for everything in docs/spec/PORT-SPEC.md §6 step 4 that sits *after* the RNG draw stream:
the candidate score, `GetDistanceInfo`, `CheckPlacement`, and the five terrain/water/volume
gates. `OBB.SqrDistance` is the one piece deliberately not covered here — see docs/spec/GJK-SPEC.md.

Bodies are verbatim ILSpy 9.0 output from `RustDedicated_Data/Managed/Assembly-CSharp.dll`
(`OBB` from `Rust.Global.dll`). Do not tidy them; operand order and association are the spec.
Measurements and history behind these rules: `claude_docs/research/2026-10-03-doc-trims/PLACEMENT-SPEC-evidence.md`.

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
score for this prefab, `num` the count of accepted candidates, `num4` the candidate's score:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
int num = 0;
bool result = false;
int num2 = int.MinValue;
SpawnInfo spawnInfo = default(SpawnInfo);
for (int i = 0; i < attempts; i++)
{
    float x2 = SeedRandom.Range(ref seed, x, max);
    float z2 = SeedRandom.Range(ref seed, z, max2);
    float normX = TerrainMeta.NormalizeX(x2);
    float normZ = TerrainMeta.NormalizeZ(z2);
    float num3 = SeedRandom.Value(ref seed);
    float factor = Filter.GetFactor(normX, normZ);
    if (factor * factor < num3)
    {
        continue;
    }
    float height = heightMap.GetHeight(normX, normZ);
    Vector3 pos = new Vector3(x2, height, z2);
    Quaternion rot = prefab.Object.transform.localRotation;
    Vector3 scale = prefab.Object.transform.localScale;
    Vector3 vector = pos;
    prefab.ApplyDecorComponents(ref pos, ref rot, ref scale);
    DistanceInfo distanceInfo = GetDistanceInfo(spawns, prefab, pos, rot, scale, vector);
    if (distanceInfo.minDistanceSameType < minDistanceSameType || distanceInfo.minDistanceDifferentType < minDistanceDifferentType || ((bool)dungeonEntrance && distanceInfo.minDistanceDungeonEntrance < dungeonEntrance.MinDistance))
    {
        continue;
    }
    int num4 = priorityScore;
    if (distanceInfo.minDistanceSameType != float.MaxValue)
    {
        float num5 = distanceInfo.minDistanceSameType / (float)World.Size;
        int num6 = Mathf.RoundToInt((float)priorityScore * num5 * num5 * (1f / 60f) * 2f);
        if (DistanceSameType == DistanceMode.Min)
        {
            num4 -= num6;
        }
        else if (DistanceSameType == DistanceMode.Max)
        {
            num4 += num6;
        }
    }
    if (distanceInfo.minDistanceDifferentType != float.MaxValue)
    {
        float num7 = distanceInfo.minDistanceDifferentType / (float)World.Size;
        int num8 = Mathf.RoundToInt((float)priorityScore * num7 * num7 * (1f / 60f) * 1f);
        if (DistanceDifferentType == DistanceMode.Min)
        {
            num4 -= num8;
        }
        else if (DistanceDifferentType == DistanceMode.Max)
        {
            num4 += num8;
        }
    }
    if (num4 <= num2 || !prefab.ApplyTerrainFilters(pos, rot, scale) || !prefab.ApplyTerrainAnchors(ref pos, rot, scale, Filter) || !component.CheckPlacement(pos, rot, scale, minCorners, allowAdjacentTier))
    {
        continue;
    }
    if ((bool)dungeonEntrance)
    {
        Vector3 vector2 = pos + rot * Vector3.Scale(scale, dungeonEntrance.transform.position);
        Vector3 vector3 = dungeonEntrance.SnapPosition(vector2);
        pos += vector3 - vector2;
        if (!dungeonEntrance.IsValidSpawnPosition(vector3))
        {
            continue;
        }
        vector = vector3;
    }
    if (!prefab.ApplyTerrainChecks(pos, rot, scale, Filter) || !prefab.ApplyWaterChecks(pos, rot, scale) || !prefab.ApplyEnvironmentVolumeChecks(pos, rot, scale) || prefab.CheckEnvironmentVolumes(pos, rot, scale, EnvironmentType.Underground | EnvironmentType.TrainTunnels))
    {
        continue;
    }
```

Then `bool flag = false;` and the `TerrainPathConnect` boat-pathfinder loop, which sets `flag` when
no undirected path reaches the map edge — see PORT-SPEC §6 step 4; five prefabs only. The accept
block that follows it is:

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
if (!flag)
{
    SpawnInfo spawnInfo2 = default(SpawnInfo);
    spawnInfo2.prefab = prefab;
    spawnInfo2.position = pos;
    spawnInfo2.rotation = rot;
    spawnInfo2.scale = scale;
    if ((bool)dungeonEntrance)
    {
        spawnInfo2.dungeonEntrance = true;
        spawnInfo2.dungeonEntrancePos = vector;
    }
    num2 = num4;
    spawnInfo = spawnInfo2;
    result = true;
    num++;
    if (num >= 8 || DistanceDifferentType == DistanceMode.Any)
    {
        break;
    }
}
```

`TryFindSpawn` returns `result`, handing back `spawnInfo` as `resultSpawn` and `num2` as
`resultScore`; the caller adds the winner to the spawn list. The group level:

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

<!-- spec: Assembly-CSharp/PlaceMonuments -->
```csharp
private DistanceInfo GetDistanceInfo(List<SpawnInfo> spawns, Prefab<MonumentInfo> prefab, Vector3 monumentPos, Quaternion monumentRot, Vector3 monumentScale, Vector3 dungeonPos)
{
    DistanceInfo result = default(DistanceInfo);
    result.minDistanceSameType = float.MaxValue;
    result.maxDistanceSameType = float.MinValue;
    result.minDistanceDifferentType = float.MaxValue;
    result.maxDistanceDifferentType = float.MinValue;
    result.minDistanceDungeonEntrance = float.MaxValue;
    result.maxDistanceDungeonEntrance = float.MinValue;
    OBB oBB = new OBB(monumentPos, monumentScale, monumentRot, prefab.Component.Bounds);
    if (spawns != null)
    {
        foreach (SpawnInfo spawn in spawns)
        {
            float num = new OBB(spawn.position, spawn.scale, spawn.rotation, spawn.prefab.Component.Bounds).SqrDistance(oBB);
            if (spawn.prefab.Folder == prefab.Folder)
            {
                if (num < result.minDistanceSameType) { result.minDistanceSameType = num; }
                if (num > result.maxDistanceSameType) { result.maxDistanceSameType = num; }
            }
            else
            {
                if (num < result.minDistanceDifferentType) { result.minDistanceDifferentType = num; }
                if (num > result.maxDistanceDifferentType) { result.maxDistanceDifferentType = num; }
            }
        }
        foreach (SpawnInfo spawn2 in spawns)
        {
            if (spawn2.dungeonEntrance)
            {
                float sqrMagnitude = (spawn2.dungeonEntrancePos - dungeonPos).sqrMagnitude;
                if (sqrMagnitude < result.minDistanceDungeonEntrance) { result.minDistanceDungeonEntrance = sqrMagnitude; }
                if (sqrMagnitude > result.maxDistanceDungeonEntrance) { result.maxDistanceDungeonEntrance = sqrMagnitude; }
            }
        }
    }
    if (TerrainMeta.Path != null)
    {
        foreach (MonumentInfo monument in TerrainMeta.Path.Monuments)
        {
            float num2 = monument.SqrDistance(oBB);
            if (num2 < result.minDistanceDifferentType) { result.minDistanceDifferentType = num2; }
            if (num2 > result.maxDistanceDifferentType) { result.maxDistanceDifferentType = num2; }
        }
        foreach (DungeonGridInfo dungeonGridEntrance in TerrainMeta.Path.DungeonGridEntrances)
        {
            float num3 = dungeonGridEntrance.SqrDistance(dungeonPos);
            if (num3 < result.minDistanceDungeonEntrance) { result.minDistanceDungeonEntrance = num3; }
            if (num3 > result.maxDistanceDungeonEntrance) { result.maxDistanceDungeonEntrance = num3; }
        }
    }
    if (result.minDistanceSameType      != float.MaxValue) { result.minDistanceSameType      = Mathf.Sqrt(result.minDistanceSameType); }
    if (result.maxDistanceSameType      != float.MinValue) { result.maxDistanceSameType      = Mathf.Sqrt(result.maxDistanceSameType); }
    if (result.minDistanceDifferentType != float.MaxValue) { result.minDistanceDifferentType = Mathf.Sqrt(result.minDistanceDifferentType); }
    if (result.maxDistanceDifferentType != float.MinValue) { result.maxDistanceDifferentType = Mathf.Sqrt(result.maxDistanceDifferentType); }
    if (result.minDistanceDungeonEntrance != float.MaxValue) { result.minDistanceDungeonEntrance = Mathf.Sqrt(result.minDistanceDungeonEntrance); }
    if (result.maxDistanceDungeonEntrance != float.MinValue) { result.maxDistanceDungeonEntrance = Mathf.Sqrt(result.maxDistanceDungeonEntrance); }
    return result;
}
```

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

<!-- spec: Assembly-CSharp/MonumentInfo -->
```csharp
public bool CheckPlacement(Vector3 pos, Quaternion rot, Vector3 scale, int minCorners = 3, bool allowAdjacentTier = false)
{
    OBB oBB = new OBB(pos, scale, rot, Bounds);
    Vector3 point = oBB.GetPoint(-1f, 0f, -1f);
    Vector3 point2 = oBB.GetPoint(-1f, 0f, 1f);
    Vector3 point3 = oBB.GetPoint(1f, 0f, -1f);
    Vector3 point4 = oBB.GetPoint(1f, 0f, 1f);
    int topology = TerrainMeta.TopologyMap.GetTopology(point);
    int topology2 = TerrainMeta.TopologyMap.GetTopology(point2);
    int topology3 = TerrainMeta.TopologyMap.GetTopology(point3);
    int topology4 = TerrainMeta.TopologyMap.GetTopology(point4);
    int num = (allowAdjacentTier ? TierToMaskWithNeighbours(Tier) : TierToMask(Tier));
    int num2 = 0;
    if ((num & topology) != 0)
    {
        num2++;
    }
    if ((num & topology2) != 0)
    {
        num2++;
    }
    if ((num & topology3) != 0)
    {
        num2++;
    }
    if ((num & topology4) != 0)
    {
        num2++;
    }
    if (num2 < minCorners)
    {
        return false;
    }
    WaterBody componentInChildren = GetComponentInChildren<WaterBody>();
    if (componentInChildren == null || componentInChildren.Type != WaterBodyType.Lake)
    {
        return true;
    }
    if (pos.y + componentInChildren.MinWaterLevel() < 1f)
    {
        return false;
    }
    return true;
}

public static int TierToMask(MonumentTier tier)
{
    int num = 0;
    if ((tier & MonumentTier.Tier0) != 0) { num |= 0x4000000; }
    if ((tier & MonumentTier.Tier1) != 0) { num |= 0x8000000; }
    if ((tier & MonumentTier.Tier2) != 0) { num |= 0x10000000; }
    return num;
}
```

Supporting bodies. These live in three different types, so they are quoted separately — `GetPoint`
is `OBB`'s, not the topology map's, and `Index` is inherited from `TerrainMap`:

<!-- spec: Rust.Global/OBB -->
```csharp
public Vector3 GetPoint(float x, float y, float z)
{
    return position + x * extents.x * right + y * extents.y * up + z * extents.z * forward;
}
```

<!-- spec: Assembly-CSharp/TerrainTopologyMap -->
```csharp
public int GetTopology(Vector3 worldPos)
{
    float normX = TerrainMeta.NormalizeX(worldPos.x);
    float normZ = TerrainMeta.NormalizeZ(worldPos.z);
    return GetTopology(normX, normZ);
}

public int GetTopology(float normX, float normZ)
{
    int x = Index(normX);
    int z = Index(normZ);
    return GetTopology(x, z);
}

public int GetTopology(int x, int z)
{
    return src[z * res + x];
}
```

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

<!-- spec: Assembly-CSharp/WaterBody -->
```csharp
public float MinWaterLevel()
{
    float num = base.transform.position.y;
    if (Triggers == null || Triggers.Length == 0)
    {
        return num;
    }
    Collider[] triggers = Triggers;
    foreach (Collider collider in triggers)
    {
        if (!(collider == null))
        {
            num = Mathf.Min(num, collider.bounds.max.y);
        }
    }
    return num;
}
```

Notes:

- Corner order is `(-1,0,-1) (-1,0,1) (1,0,-1) (1,0,1)` — the *second* and *third* are swapped
  relative to the `(−,−) (+,−) (−,+) (+,+)` order used in `EnvironmentVolumeEx`. Irrelevant to the
  count, but keep it if you mirror the sequence.
- `y = 0f` kills the `up` term exactly. `x`/`z` are `±1f`, so `x * extents.x` is exact; the only
  rounding is the three Vector3 adds, which round per component at the field store — association is
  `((position + rx) + uy) + fz`, matching GJK-SPEC's corner rule.
- **`num2 >= minCorners` of 4**, where `minCorners` defaults to 3 but is 3, 2 or 1 depending on which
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

<!-- spec: Assembly-CSharp/TerrainFilter -->
```csharp
public class TerrainFilter : PrefabAttribute
{
    public SpawnFilter Filter;

    public bool CheckPlacementMap = true;

    public bool CheckTerrainBounds;

    public float CheckTopologyRadius;

    public bool Check(Vector3 pos)
    {
        if (CheckTerrainBounds && TerrainMeta.OutOfBounds(pos))
        {
            return false;
        }
        return Filter.GetFactor(pos, CheckPlacementMap, CheckTopologyRadius) > 0f;
    }
```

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

<!-- spec: Assembly-CSharp/TerrainCheck -->
```csharp
public class TerrainCheck : PrefabAttribute
{
    public bool Rotate = true;

    public float Extents = 1f;

    public bool Check(Vector3 pos)
    {
        float extents = Extents;
        float height = TerrainMeta.HeightMap.GetHeight(pos);
        float num = pos.y - extents;
        float num2 = pos.y + extents;
        if (num > height)
        {
            return false;
        }
        if (num2 < height)
        {
            return false;
        }
        return true;
    }
```

`num`/`num2` are `float` **locals** — both narrow. `GetHeight` is already exact in the port.
`num > height` and `num2 < height` are the flip-sensitive pair: a monument sitting exactly
`Extents` above the terrain is on the boundary.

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
result reduces to `GetWaterLevel(pos, false)`:

<!-- spec: Assembly-CSharp/WaterLevel -->
```csharp
public static float GetWaterLevel(Vector3 pos, bool waves)
{
    waves = waves && WaterSystem.Instance != null;
    float normX = TerrainMeta.NormalizeX(pos.x);
    float normZ = TerrainMeta.NormalizeZ(pos.z);
    float num = (TerrainMeta.WaterMap ? TerrainMeta.WaterMap.GetHeight(pos) : TerrainMeta.Position.y);
    float num2 = WaterSystem.OceanLevel;
    OceanSimulation oceanSimulation = (waves ? WaterSystem.Instance.GetOceanSimulation(pos) : null);
    if (waves) { num2 += oceanSimulation.MaxLevel(); }
    if (num < num2 && (!TerrainMeta.TopologyMap || TerrainMeta.TopologyMap.GetTopology(normX, normZ, 384)))
    {
        float num3 = WaterSystem.OceanLevel;
        if (waves) { num3 += oceanSimulation.GetHeight(pos); }
        return Mathf.Max(num, num3);
    }
    return num;
}
```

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

<!-- spec: Assembly-CSharp/TerrainTopologyMapJobUtil -->
```csharp
internal static int GetTopologyRadius(NativeArray<int>.ReadOnly src, int res, float radius, int x_min, int x_mid, int x_max, int z_min, int z_mid, int z_max)
{
    int num = 0;
    float num2 = radius * radius;
    for (int i = z_min; i <= z_max; i++)
    {
        int num3 = i - z_mid;
        int num4 = num3 * num3;
        for (int j = x_min; j <= x_max; j++)
        {
            int num5 = j - x_mid;
            if (!((float)(num5 * num5 + num4) > num2))
            {
                num |= src[i * res + j];
            }
        }
    }
    return num;
}
```

The `Index` bounds are computed in **Mono** (widened), the disc test runs in **Burst** (f32). The
bug PORT-SPEC already records — a squared distance in *cells* compared against a radius in *metres*
— is visible here: `num2 = radius * radius` in metres², `num5² + num4` in cells². At side res 2048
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
