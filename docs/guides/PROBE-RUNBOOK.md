# PROBE-RUNBOOK

What to run when the machine is free, in what order, and what proves each gap closed.

Written 2026-09-02 on `lane-probe`. **Every probe change on this branch is UNEXERCISED.** It
compiles clean against build 287's assemblies (`dotnet build probe/MapExplorer.WorldProbe.csproj -c
Release` — 0 errors) and nothing else. Two `RustDedicated` servers belonging to another session were
live throughout, and deploying a probe under a live server is how a capture gets corrupted, so no
run was made and no output file below has ever existed.

## Preconditions — check all four before the first capture

1. **No `RustDedicated` running.** `Get-Process RustDedicated -ErrorAction SilentlyContinue` must
   return nothing. `probe-run.ps1` overwrites `HarmonyMods/MapExplorer.WorldProbe.dll` in the shared
   server install; a live server holds the old one and the new one lands mid-run.
2. **Disk.** 14 GB free at the time of writing, on a 931 GB volume at 99%. §A totals **~2.6 GB** of
   trace plus roughly the same again in per-run server identity directories under
   `C:/steamcmd/steamapps/common/rust_dedicated/server/`, which are NOT cleaned up by the script.
   Delete stale identities first. **Do not run any size-4500 `-AllStages` capture in the same
   sitting — that one alone is 13.5 GB.**
3. **Build 287.** `Protocol: 2632.287.1` in the server log. If the game has wiped again, re-read
   §D before trusting `monument-scores-*.bin`, because §D is a story about exactly that.
4. **Deploy from THIS branch.** `task probe:deploy` builds whatever tree it is run from. Run it from
   the `lane-probe` worktree or merge first; a deploy from `stages-next` silently captures the old
   probe and every check below passes vacuously except the ones that fail confusingly.

## A. The captures, in order

Ordered cheapest-first and by what unblocks what. Sizes are measured from the equivalent existing
traces, named per row.

| # | command | ~size | closes |
|--:|---|--:|---|
| 1 | `pwsh -File scripts/capture/probe-run.ps1 -Seed 1337 -Size 4500 -Name rules-1337-4500-dungeon -AssetRules` | 300 MB | §C — `dungeonComponents` |
| 2 | ~~`-Seed 1337 -Size 5000 -Name mountain-1337-5000-mat -MonumentFolders mountain -MonumentOrders 11 -PlacementMatrix mountain`~~ | 330 MB | §B — **DONE 2026-09-02, residual closed** |
| 2b | `-Seed 1337 -Size 4500 -Name 4500-1337-mat -MonumentFolders mountain -MonumentOrders 100 -PlacementMatrix '*'` | 531 MB | **DONE** — the 4500 matrices, borrowed into `4500-1337-connect`; covers orders ≤ 100 only |
| 2c | `-Seed 12345 -Size 1000 -Name 1000-12345-mat -MonumentFolders mountain -MonumentOrders 45 -PlacementMatrix '*'` | ~100 MB | the 1000 matrices — without them the newly registered instances fall back and FAIL on `1000-12345-all2` |
| 3 | `pwsh -File scripts/capture/probe-run.ps1 -Seed 12345 -Size 1000 -Name 1000-12345-all3 -AllStages` | 850 MB | §E — the `DungeonVolume` offset |
| 4 | `pwsh -File scripts/capture/probe-run.ps1 -Seed 1337 -Size 4500 -Name 287-gates-1337-4500 -MonumentFolders monument/harbor,monument/fishing_village,tunnel-entrance -MonumentOrders 35,37,45 -MonumentLimit 3000000` | 700 MB | §D — build-287 gate numbers |

Run 1 and 2 first: they are the two that were *only* ever blocked on a machine being free, and
neither depends on anything else. Run 4 last — it is the one whose probe change is the most
invasive, and §D's check tells you within the first thirty seconds of the log whether it will
produce anything, so there is no reason to spend the capture blind.

`-MonumentLimit 3000000` on run 4 is not a typo: the 286 predecessor `4500-1337-gates2` wrote 78932
candidates at order 35 with that limit, and the default 200000 would silently CAP at 4500. The
script prints `CAPPED at N records` if it does.

After every run, `verify.ps1` against the paired trace, and `git status` on `traces/` — nothing in
this runbook writes to `worldgen/`.

---

## B. `localToWorld` / `localToWorld.inverse` — RUN 2026-09-02, AND THE DIAGNOSIS WAS WRONG

**Captured as `traces/mountain-1337-5000-mat`, and it closed the residual — but not in the way this
section predicted.** The check below said "the port's own composed `worldToLocal` diffed against
these 16 uints, entry by entry. That diff is the deliverable." The diff is **empty**: `unity/matrix.rs`
reproduces all 32 floats bit for bit from the captured inputs, negative zeros and the 3-4 ulp
deviations from the exact transpose included. `MatrixScripting::Inverse` had nothing left to give.

The fault was in what the port fed `TRS`. `landmarks.json` records `Transform.rotation` and
`Transform.lossyScale` — decompositions of the world matrix, not the arguments `World.SpawnPrefab`
passed — and `lossyScale` renders an exact `1.0` as `1.00000024`. Reading `pos`/`rot`/`scale` out of
this same capture took order 11 from 470/21/421 to **EXACT on all four layers**, and the same change
took eleven more `PlaceMonuments` instances at 4500 from a residual each to bit-exact. See
docs/status/COVERAGE.md §1.

A second capture, `traces/4500-1337-mat` (`-MonumentOrders 100 -PlacementMatrix '*'`), supplies the
4500 file; it is borrowed into `4500-1337-connect` with a PROVENANCE note and a per-order check on
raw position bits. **Orders past 100 are still uncovered** — extend with a higher `-MonumentOrders`.

The generalisable lesson is in `stages/monument_terrain.rs`: an ulp-scale residual reads as wrong
arithmetic but is equally the signature of right arithmetic fed an input that is an ulp wrong.
Capture the arguments before transcribing the function.

### What the section originally said

**Change:** new `probe/PlacementMatrixDump.cs`, `MAPX_PLACEMENT_MATRIX`, wired through
`probe-run.ps1 -PlacementMatrix`. Output `placement-matrices.json`.

**Why a postfix and not a transpiler.** `TerrainPlacementEx.ApplyTerrainPlacements` composes the two
matrices as loop locals:

```csharp
Vector3 pos2 = pos + rot * Vector3.Scale(placement.worldPosition, scale);
Quaternion q  = rot * placement.worldRotation;
Matrix4x4 localToWorld = Matrix4x4.TRS(pos2, q, scale);
Matrix4x4 inverse = localToWorld.inverse;
placements[i].Apply(localToWorld, inverse);
```

They are a pure function of arguments the postfix also receives, so the postfix re-executes those
four lines — the same native `Matrix4x4.TRS` and the same native `inverse`, in the same process, on
the same inputs. That is bit-identical to what `Apply` consumed and it cannot desync the way an IL
anchor can. §D is the cautionary tale that made that the default.

**Floats are dumped twice**, decimal and raw IEEE-754 bits (`localToWorldBits`, `worldToLocalBits`,
and a `bits` array on every Vector3/Quaternion). The question is worth less than a ulp and Json.NET's
`"R"` is not something to stake a ulp on. **Read the `*Bits` fields; treat the decimals as a
comment.**

**Matrix order is ROW-MAJOR** — `m00 m01 m02 m03 m10 … m33`, i.e. `m[row, col]`. That is NOT Unity's
`Matrix4x4[int]` indexer, which is column-major. A reader that gets this wrong transposes the
rotation and still parses.

### Check it closed

```
traces/mountain-1337-5000-mat/placement-matrices.json
```

- exists, `"capped": false`, and `records` has **at least one** entry with `"order": 11`,
  `"stage": "PlaceMonuments"` and a `fullName` under `mountain/mountain_1`.
- `worldToLocalBits` is not all zeros and is not the exact bit pattern of an f64-accurate inverse —
  if it *is* the accurate one, the whole diagnosis in COVERAGE §1 is wrong and that is the finding.
- The port's own composed `worldToLocal` diffed against these 16 uints, entry by entry. That diff is
  the deliverable; the current transcription scores 470 height / 21 biome / 421 splat and an
  f64-accurate inverse scores *worse* (522/27/501), which is why guessing is over.

If the file is absent, the log line to look for is `placement matrix: enabled` (patch installed) and
then `placement matrix: wrote N records`. Absent `enabled` means the target signature moved; absent
`wrote` with `enabled` present means the scope string matched nothing — retry with
`-PlacementMatrix '*'`, which is affordable on a run that stops at order 11.

**Flush timing was the one real trap here and it is handled.** A Mountains capture stops at order 11
and never reaches `WorldSerialization.Save`, and at ~2 records `FlushEvery` would never fire. The
dump is therefore also flushed from `StagePatches.StagePostfix`, *before* the stage record that
`probe-run.ps1` waits on is written.

---

## C. `dungeonComponents` — ANSWERED: the dump does not filter them out

**The field is not filtered and it is not absent from the objects. The code that emits it did not
exist when the capture was taken.** `AssetRuleSweep.DungeonComponents` landed in commit `b84e4b6` at
**2026-09-01 23:01**; `traces/rules-1337-4500-assets2` was written at **2026-09-01 22:06**, 55
minutes earlier. There is no bug to fix. The gap is one 8-minute run.

The gate was the one thing worth checking rather than assuming, because a wrong gate would look
identical from the outside. It is right, measured against the existing capture rather than reasoned
about:

- `Prefab.Folder = Path.GetDirectoryName(name)`, which on Windows yields **backslashes**.
- `assetrules.json`'s 145 dungeon records spell it
  `assets\\bundled\\prefabs\\autospawn\\tunnel`, `…\\tunnel-link`, `…\\underwater-lab-segment`, and
  so on — the folder is the last path element, with no deeper nesting.
- `IsDungeonFolder` normalises `\` → `/`, trims a trailing `/`, and `EndsWith`-matches the nine
  names. All nine match. `EndsWith` rather than `Contains` is load-bearing: `/tunnel` would
  otherwise swallow `/tunnel-station`.

**Change made:** `assetrules.json` now carries a top-level `"dungeonWalk": true`. A capture written
before the walk existed carries no `dungeonComponents` on any record, which is indistinguishable
from a run where no dungeon folder was loaded — and the first reading of the existing capture was
exactly that ambiguity. A reader that requires this key fails loudly on an old file instead of
concluding "no components".

### Check it closed

Against `traces/rules-1337-4500-dungeon/assetrules.json`:

- top level has `"dungeonWalk": true` and `"capped": false`.
- ~384 prefab records over ~61 folders, of which **145 across the nine dungeon folders** —
  `tunnel` 25, `tunnel-station` 8, `tunnel-upwards` 48, `tunnel-link` 22, `tunnel-transition` 4,
  `underwater-lab-base` 5, `underwater-lab-segment` 29/33, `underwater-lab-end` 3,
  `underwater-lab-transition` 1.
- **non-empty `dungeonComponents` on more than zero of them.** Specifically: `gridCells` non-empty
  on the `tunnel` records, `gridLinks` non-empty on `tunnel-link`, `baseLinks` non-empty on
  `underwater-lab-segment` **with a non-empty `sockets` and `volumes` inside each**, and
  `baseTransitions` non-empty on `underwater-lab-transition`.
- every other record has `dungeonComponents: {}` — the folder gate working, not failing.

`baseLinks[].volumes[]` carrying `center`/`size`/`localPosition`/`localRotation` is the whole of what
`DungeonBaseLink.GetBounds` needs, and `GenerateDungeonBase`'s topology-only 5571 bytes come from
three `TerrainModifier`s that are already captured — so this run is the last thing between
`GenerateDungeonGrid`/`GenerateDungeonBase` and a port.

---

## D. Empty `monument-scores-*.bin` — ANSWERED: build 287 moved the loop

**Root cause, from the capture's own server log** (`traces/287-ue-1337-4500-server.log:39`):

```
[mapx] monument score: anchors not found (GetDistanceInfo -1, score store -1, pos False,
       rot False, scale False, prefab False) — running unpatched
...
[mapx] monument score: wrote 0 candidates for order 13
```

Every anchor missed, which is not what a renamed local looks like. `PlaceMonuments.Process` on build
287 **does not contain the candidate loop at all**: 287 hoisted it into a new private
`TryFindSpawn(prefab, spawns, ref seed, …, int attempts, out SpawnInfo, out int)`, leaving `Process`
with the relaxation-tier scaffolding and a second caller, `PlaceRemainingMonuments`. The transpiler
was patching a method with no `GetDistanceInfo` call, no 10 000 literal and no `SpawnInfo` stores in
it. `StageFinished` then flushed the empty buffer, which is why the files exist and are 0 bytes
rather than missing. The same probe on 286 wrote 78932 candidates at order 35
(`4500-1337-gates2-server.log:175`).

**Change made:** `MonumentScoreTrace` targets `PlaceMonuments.TryFindSpawn`, falling back to
`Process(uint)` for an older build. Three anchors needed more than a retarget, each a build-shape
change:

| anchor | 286 | 287 | fix |
|---|---|---|---|
| score store | `num9 -= Mathf.RoundToInt(…)` — call, sub, stloc adjacent | `int num6 = RoundToInt(…); … num4 -= num6`, behind a `DistanceSameType` branch | windowed scan (16) for the first add/sub-then-store after the first `RoundToInt`; still matches the adjacent form |
| `prefab` | a local | a **parameter** — `spawnInfo2.prefab = prefab` feeds off `ldarg.1` | the stfld-feeder search accepts `ldarg` as well as `ldloc` |
| candidate index `k` | `ldloc i; ldc.i4 10000; blt` | `ldloc i; ldarg attempts; blt` (10 000 from `Process`, 40 000 from `PlaceRemainingMonuments`) | added the ldarg form, distinguished from the `TerrainPathConnect` foreach's `blt` (whose bound is `ldlen; conv.i4`) |

The gate (`ldloc score; ldloc best; ble`) and the accept store (`ldloc score; stloc best`) were
already right and are unchanged.

### The stream's shape changed — a reader must know this

The 72-byte record layout is **unchanged**, so an existing reader still parses. Two things about its
contents did change, because the patch target is now the callee:

1. **`k` restarts at 0 on every `TryFindSpawn` call**, not once per stage. A call boundary is where
   `k` stops increasing. Do not assume monotonicity.
2. **The stream now also covers `PlaceRemainingMonuments`' nine placement rungs**, which a
   `Process`-scoped patch could not have seen. A port replaying this must model
   `Process` → `TryFindSpawn` and `PlaceRemainingMonuments` → `TryFindSpawn` in that order.

### Check it closed

`probe-run.ps1` already audits this and its warning is the fastest signal:

```
   35 Harbors                 EMPTY score stream — MonumentScoreTrace's transpiler anchors
                              did not bind; see the server log for 'monument score:'
```

- In the server log, within the first minute: `monument score: … patched PlaceMonuments.TryFindSpawn`
  followed by `monument score: gate at score local N, best local M`. **If instead you see `anchors
  not found`, kill the run — it will produce 0-byte files again and cost 700 MB and eight minutes to
  say so.** The log line names which anchor missed.
- `monument-scores-035.bin` / `-037.bin` / `-045.bin` all non-zero, and `Length % 72 == 0`.
- Not equal to `3000000 * 72`; the script prints `CAPPED` if it is.
- `worldgen-lab replay` against the new trace reproduces the 286 gate percentages on build 287 — 100% at
  order 35 (`DungeonGridInfo.IsValidSpawnPosition`, ported today against 286 numbers) and the
  divergence at candidate 1830 at order 37. **The point of this capture is that those two numbers
  stop being build-286 claims.** Order 45 was 47994/47994 on 286.
- `verify.ps1` skips zero-byte `monument-draws-*.bin` now, so a repeat is visible rather than
  silently green — but note it does **not** skip zero-byte `monument-scores-*.bin`. Read the audit
  line above rather than relying on the sweep.

---

## E. The `DungeonVolume` offset

**Change:** `MonumentDump`'s `dungeonEntrance` record gains `volume` and `volumes`.

`DungeonGridInfo.IsValidSpawnPosition` opens with

```csharp
OBB bounds = GetComponentInChildren<DungeonVolume>().GetBounds(position, Quaternion.identity);
// DungeonVolume.GetBounds:
position += rotation * (transform.localRotation * bounds.center + transform.localPosition);
```

`prefab/dungeon.rs` took Harbors from 12.6% to 100% by assuming that offset is zero, on a 1-of-23 fit:
candidate 9934 rejected at `dx=0.00, dz=-3.00`, exactly where the recorded stream diverges. Good
evidence, not a measurement.

`volume` is the component the game's own call resolves to — `GetComponentInChildren<DungeonVolume>()`
with **no** `includeInactive` argument, matching the game exactly, because an inactive volume the
game would skip must not silently become the answer. `$offset` on it is that expression evaluated
in-game at `rotation = identity`, the call `IsValidSpawnPosition` makes, so the comparison is one
Vector3 rather than a re-derived composition. `volumes` lists all of them including inactive, so a
disagreement is visible rather than mysterious.

The record sits **outside** the `MAPX_MONUMENT_RULES` gate, so the cheap `-AllStages` profile
(`MONUMENT_RULES=0`) carries it. Any capture with `MAPX_MONUMENT_DUMP=1` that reaches order 45
answers; run 3 is chosen because it is the cheapest such run and doubles as a fresh build-287
whole-pipeline trace at size 1000.

### Check it closed

In `traces/1000-12345-all3/monuments.json`, on the `harbor_1` / `harbor_2` records and on the four
`entrance_bunker_*`:

- `dungeonEntrance.volume` is **non-null**, and `volume.$offset` is a real Vector3.
- If `$offset` is `(0, 0, 0)` the port's assumption is **confirmed by measurement** and
  `prefab/dungeon.rs` needs no change — write that down, because it is currently unwritten.
- If it is not zero, `prefab/dungeon.rs`'s 100% at order 35 is a coincidence of one candidate and the
  re-score against §D's build-287 stream is the test.
- `volumes` having more than one entry means "the first one" is a choice; check that
  `volume.name` equals `volumes[0].name` and that `volumes[0].activeInHierarchy` is true.

---

## F. The mesh stages — assessment, and the answer is "not yet, and here is the cheaper oracle"

`GenerateRiverMeshes`, `GenerateRoadMeshes`, `GenerateRailMeshes`, `GenerateWireMeshes` and
`CollateTrainTracks` are NOMOVE at both sizes and spawn no prefabs, so neither the eight-map diff nor
the spawn dump can see them. `GenerateTextures` and `GenerateTerrainMesh` are registered and vacuous
for a different reason — they copy finished maps into `World`'s dictionary — and belong to the
serialiser, not here.

**They are not unobservable. They are observable one hop downstream, and that hop already has an
oracle in every capture on disk.** Measured from `traces/4500-1337-connect/stages.jsonl`:

| stage | order @4500 | what it leaves behind |
|---|--:|---|
| `GenerateRiverMeshes` | 30/31 | a `WaterBody` + **`AddToWaterMap`** per river mesh object |
| `GenerateRailMeshes` | 166/167 | a `MeshCollider` + **`AddToHeightMap`** per rail mesh |
| `GenerateRoadMeshes` | 168/169 | a `MeshCollider` + **`AddToHeightMap`** per road mesh (roads with `Hierarchy >= 2` skipped) |
| `ProcessProceduralObjects` | **172/173** | runs them: **6907 `AddToHeightMap`, 108 `AddToWaterMap`, 22 `AddToAlphaMap`** nested records, and moves height, topology, water and alpha |

So the mesh vertices those three stages build are the *input* to a terrain write that a plain layer
diff already scores, and `ProcessProceduralObjects` @173 is **unported**. If it comes out bit-exact,
the three mesh stages are proven exact as far as anything reachable from a `.map` can tell — which is
the only claim the port needs. A vertex dump would be a strictly stronger claim about a quantity the
`.map` never contains.

The other two are worse targets than they look:

- **`GenerateWireMeshes` is `TerrainMeta.Path.CreateWires()` and nothing else.** No terrain
  component is attached, so nothing downstream reads it. It is decoration.
- **`CollateTrainTracks` is not deterministic in the shape an oracle needs.** It opens with
  `Object.FindObjectsByType<TrainTrackSpline>(FindObjectsSortMode.None)` — explicitly unsorted — and
  then does an O(n²) pairwise node-joining walk over that array. Its output is train-network
  connectivity consumed by runtime train AI, not by worldgen, and it reaches the `.map` through
  nothing. Building an oracle for it means first establishing that the enumeration order is stable,
  which the API documents that it is not.

**What a direct mesh oracle would have to record**, if the downstream route ever fails and the blame
lands here: per `PathList.MeshObject` (roads, rivers) and per `PathMeshTemplate` after `Generate()`
(rails) — the object's world `Position`, and the `Mesh`'s `vertices`, `normals`, `uv` and
`triangles`. `Mesh.vertices` returns a fresh `Vector3[]` copy per call, so this is a real allocation
per mesh but a bounded one. Order of magnitude at 4500: roads 5638 path nodes over 88 paths (63 of
them skipped by the `Hierarchy >= 2` gate), rails 3162 over 37 — call it a few hundred mesh objects
of a few thousand vertices, so **tens of MB as raw little-endian f32, and gigabytes as JSON.** It
would need a new binary writer next to `Trace.WriteBytes` and a new Rust-side comparator; JSON is not
an option.

**Verdict: not worth building now.** The cost is a new binary artefact, a new comparator, and — the
part that dominates — porting `PathList.CreateMesh` and `PathMeshTemplate.Generate`, a mesh
deformation subsystem, purely to have something to compare against. The benefit is a claim about
vertices that no `.map` contains, for three stages whose entire effect on the `.map` is mediated by
one already-scoreable stage.

**Do this instead, in this order:**

1. Port `ProcessProceduralObjects` @173 and score it against the layer snapshots already in
   `4500-1337-connect` and `1000-12345-all2`. No capture needed.
2. If it is exact, mark `GenerateRoadMeshes` / `GenerateRailMeshes` / `GenerateRiverMeshes`
   **PROVEN-BY-PROXY** and say exactly what the proxy is; they cannot be marked PROVEN.
3. If it fails and the blame table points at mesh vertices rather than at the `AddTo*` application,
   *then* build the vertex dump — scoped to the one path that fails, not to the whole world.
4. Leave `GenerateWireMeshes` and `CollateTrainTracks` permanently unscoreable, with the reasons
   above written down, so nobody re-derives them a third time.

---

## G. What is NOT in this runbook

- **No size-4500 `-AllStages` capture.** 13.5 GB against 14 GB free. It is the natural way to get a
  build-287 whole-pipeline trace at 4500 with the new `dungeonEntrance.volume`, and it must wait for
  disk. `traces/4500-1337-connect` (14 GB, build 287) already covers everything else at that size.
- **No fix for the truncated `.map` files** (CAPTURE-GAPS §5). That is `probe-run.ps1`'s kill
  timing, not a probe module: the script kills on the trace being complete, which is before
  `WorldSerialization.Save` finishes. Runs 1–4 above do not depend on a `.map`.
- **No change to the 72-byte score record layout.** Adding a field to disambiguate the
  `Process` / `PlaceRemainingMonuments` call sites would have been useful and would have broken the
  Rust reader, which is another lane. §D documents the ambiguity instead.
