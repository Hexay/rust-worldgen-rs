# process-reuse

Two experiments that both attack the same cost: **the Rust dedicated server pays a multi-minute,
multi-GB startup before it generates its first map, and today we pay it once per seed.**

If either works, the strongest argument for finishing the native port — cost density per candidate
seed — gets much weaker, and we learn that for two days of work instead of two months.

- **Step 1 — in-process reuse.** Generate seed A, then B, then A again in one process. If the two A
  worlds are identical, worldgen is re-entrant and one warm process can serve unlimited seeds.
- **Step 2 — snapshot/restore.** Checkpoint the process immediately before generation and restore it
  per seed. Sidesteps re-entrancy entirely: every run starts from a pristine image.

Step 2 is the fallback for step 1 and is strictly more likely to work. Step 1 is cheaper to operate
if it holds.

## What the decompile already settled

`WorldSetup.InitCoroutine` is the entry point and it is **not** re-entrant as written. Reading the
real thing (`ilspycmd -t WorldSetup Assembly-CSharp.dll`) turned up seven concrete blockers:

| # | Blocker | Handled by |
|---|---|---|
| 1 | `GameManager.Destroy(base.gameObject)` on the last line — WorldSetup destroys itself, and the 90 `ProceduralComponent`s are its children | `DestroyGuard` |
| 2 | `World.Serialization` is constructed in `Awake`, never in `InitCoroutine` — run 2 appends its prefabs to run 1's world | `WorldReset` |
| 3 | `TerrainMeta.Path` accumulates roads/rivers/rails; `Clear()` is only called on the *cached* branch, never the procedural one | `WorldReset` |
| 4 | `terrain = component.CreateTerrain()` overwrites the field with the created terrain, which no longer carries `TerrainGenerator` — run 2 finds none and silently reuses run 1's maps | `WorldReset` (original captured in the prefix) |
| 5 | `World.Checksum` is sticky — only assigned `if (string.IsNullOrEmpty(...))` | `WorldReset` |
| 6 | Teardown calls `FileSystem.Backend.UnloadBundles("monuments")`, `UnloadAssetScenes`, and invalidates `GameManager.server.preProcessed` / `GameManifest` / `PrefabAttribute.server` | **unhandled — see below** |
| 7 | `World.Cached` / a cached `.map` on disk makes `InitCoroutine` load instead of generate | `WorldReset` + fresh identity per run |

Blocker 6 is the one that decides this. `PrefabAttribute.server` is where `TerrainCheck`,
`TerrainFilter` and `TerrainPlacement` live — the rules `PlaceMonuments` scores candidates against.
Generation reloads the monument scenes on run 2 (`if (!World.Cached && World.Procedural)`), so the
data comes back; the question is whether it comes back *bit-identically*, and no amount of reading
answers that. That is precisely what the A/B/A test is for.

## Step 1: the A/B/A test

The harness drives a seed plan in one process and hashes each resulting world.

```
MAPX_RERUN=1337,4242,1337
```

Boot generation runs plan[0] as normal; the harness then resets and re-runs the rest. Verdict:

- **`A₁ == A₂`** — worldgen is re-entrant under our reset. One warm process, unlimited seeds.
- **`A₁ != A₂`** — the reset is incomplete. The per-run hash breakdown says which map diverged
  first, which usually names the leak.

### The control matters

`MAPX_RERUN=1337,1337` runs A twice with no B between. Run this **first**.

If A,A already diverges, the problem is per-run nondeterminism (thread scheduling, a hash-order
dependency, uninitialised memory) and not cross-seed leakage — a completely different bug, and one
that would also invalidate the A,B,A result if you found it later. A green A,A followed by a red
A,B,A is what actually isolates state carried across seeds.

The world hash is SHA-256 over the serialized maps, prefabs and paths in a fixed order — computed
independently rather than trusting `WorldSerialization.CalculateChecksum()`, whose coverage we do
not control. The game's own checksum is recorded alongside as a cross-check; if the two ever
disagree about whether two worlds match, our hash is the one covering more.

Nothing is written to disk per run — hashing is in-memory, so a 4500 sweep does not produce
hundreds of MB.

### Running it

```powershell
# control first — must be GREEN before the A/B/A result means anything
pwsh -File process-reuse/scripts/rerun.ps1 -Plan 1337,1337 -Size 1000

# the real test
pwsh -File process-reuse/scripts/rerun.ps1 -Plan 1337,4242,1337 -Size 1000

# then confirm it holds at the size that matters
pwsh -File process-reuse/scripts/rerun.ps1 -Plan 1337,4242,1337 -Size 4500 -TimeoutMinutes 45
```

Size 1000 first: it exercises every blocker above at a fraction of the wall time, and blockers 1-7
are all size-invariant. Only promote to 4500 once 1000 is green.

## Step 2: CRIU snapshot/restore

The capture box (ssh host in `MAPX_CAPTURE_HOST`; Debian 11, kernel 5.10, 4 cores, 9 GB) has **no CRIU installed**;
it is in bullseye's repos. `criu/` holds the install and the feasibility probe.

Run the probe before anything else. CRIU against a Unity process is not a given — threads, the Mono
runtime's signal handling, and open file descriptors are the usual failure modes — and the answer
is worth a day either way:

```bash
ssh "$MAPX_CAPTURE_HOST" 'bash -s' < process-reuse/criu/install-criu.sh
ssh "$MAPX_CAPTURE_HOST" 'bash -s' < process-reuse/criu/feasibility.sh
```

`feasibility.sh` escalates in three steps — a trivial process, a JIT/threaded process, then the
actual `RustDedicated` — so a failure names which layer broke rather than just saying "no".

### The design, if it survives the probe

Checkpointing at boot is not useful; the win requires checkpointing *after* asset warmup and monument
scene loading but *before* the procgen loop. `Barrier.cs` provides that point: with `MAPX_BARRIER=1`
the harness blocks the coroutine immediately before the first `ProceduralComponent.Process` and waits
on a seed file.

That also solves seed injection, which is otherwise the hard part — a restored image has
`World.Seed` already baked in and its environment restored with it. Sequence per candidate:

1. restore the image (pristine, ~1 s)
2. write the seed to the watched file
3. the barrier unblocks, sets `World.Seed`, and generation proceeds
4. read the hash, kill the process

Cost per seed becomes restore + generation, with warmup paid once ever.

**4 cores and 9 GB is not enough for size 4500.** Prove the mechanism at 1000 on this box; the
throughput numbers have to come from real hardware.

## Results so far

Run at size 1000, seed plan `1337,1337` (the control). **Not yet green.**

The divergence point walks forward as each blocker is fixed, which is the useful signal:

| Fix applied | First diverging stage |
|---|---|
| destroy guard (blocker 1) | 48 — `PlaceMonuments` |
| destroy leftover prefabs, clear `Monuments` | 50 — `GenerateDungeonBase` |
| clear stage accumulators (blocker 9) | 50 — `GenerateDungeonBase` |
| prefabs added to the per-stage digest | 50 — `GenerateDungeonBase`, confirmed real |

**Established:** stages 0–49 are byte-identical across two in-process runs, covering all six terrain
maps *and* every placed prefab. That includes `GenerateHeight`, `GenerateBiome`, `GenerateTopology`,
`GenerateSplat`, `GenerateErosion`, `GenerateRiverLayout` and `PlaceMonuments`. The expensive
terrain prefix reuses perfectly.

**Outstanding:** `GenerateDungeonBase` emits 63 prefabs on run 0 and 58 on run 1 from identical
inputs. Its one accumulator (`segmentsTotal`, 62 entries) is cleared and the scene is clean, so the
remaining state is elsewhere — the underwater-lab prefab set is the obvious next place to look.

### Blockers found by running, not by reading

Numbering continues the table above. Every one of these was invisible to source inspection:

| # | Blocker | Fix |
|---|---|---|
| 8 | The "Terrain Generator" GameObject is destroyed during run 0, so restoring a reference to it is a no-op and terrain setup is skipped entirely — surfacing 40 stages later as an NRE in `TerrainPlacementMap` | keep an inactive `DontDestroyOnLoad` clone, re-cloned per run |
| 9 | Stages are scene components with mutable instance state; `GenerateDungeonBase.segmentsTotal` accumulates across runs | clear list fields that were empty at baseline (`StageState`) |
| 10 | `World.SpawnedPrefabs` is a tracking dictionary, not ownership — clearing it leaves every monument, cliff and decor object in the scene for the next run's placement checks | destroy the instances, then clear |

**Blocker 6 is not the cause.** Suppressing `UnloadBundles("monuments")` and `UnloadAssetScenes`
produced a byte-identical digest, so the monument bundle reload is not what breaks re-entrancy. The
tell was that run 1's output is *reproducible* across sessions; enumeration-order nondeterminism
would have varied.

The recurring theme: **in this codebase "clear" almost never means "destroy."** `World.SpawnedPrefabs.Clear()`,
`TerrainPath.Clear()` (which leaves `Monuments`, `Landmarks`, `DungeonBaseLinks`, `OceanPatrolFar`
untouched) and clearing a link list all leave live objects behind.

## Step 2 results — PASS

Measured under WSL2 (kernel 6.18, 16 cores), CRIU 4.2, Linux dedicated server at `/opt/mapx/steam`:

| | |
|---|---|
| checkpoint (parked at stage 0) | 1.4–4.2 s |
| image size | **2.2 GB** |
| **restore** | **0.93 s** |
| restored process resumed generation | yes — `BARRIER RELEASED` |

**A ~1 s restore replaces a multi-minute warmup.** That is the whole thesis, proven end-to-end: the
image holds a fully warmed process — assets loaded, monument scenes resident — parked immediately
before stage 0, and each restore is a pristine copy of it.

Seed injection through the barrier file works, which was the non-obvious part: a restored image has
`World.Seed` and its environment baked in, so the seed has to arrive after restore.

The harness is one `netstandard2.1` binary for both platforms. It loads under Linux Mono, Harmony
patches `ProceduralComponent.ShouldRun`, and parks the process — no platform-specific build.

### What it took

Three failures, all mundane, none fundamental:

1. `inet: Connected TCP socket` — the server holds an established connection to Steam. `--tcp-close`
   closes it on restore rather than reconstructing it. Required on **both** dump and restore.
2. `Can't fork for <pid>: File exists` — a killed background job stays a zombie until reaped, and a
   zombie still owns its PID, so CRIU cannot recreate a process there. Kill, `wait`, then verify.
3. `pagemap-cache: BUG` — see below.

### Risk: WSL2 is not a trustworthy platform for this

CRIU 4.2 aborts intermittently inside `pagemap-cache` when dumping the Unity address space — roughly
one run in three, on the same code path that succeeds otherwise. WSL2's kernel *advertises*
`pagemap_scan` (`criu check --feature pagemap_scan` → supported), CRIU takes it at its word, and
asserts. CRIU 4.2 has no CLI switch to opt out.

Restore has never failed once reached; the flakiness is confined to dump. Since dump happens **once**
and restore happens per seed, this is survivable even unfixed — but it must be re-measured on a real
kernel before anything depends on it. Debian 11 / 5.10 with CRIU 3.15 predates the `pagemap_scan`
path entirely and is the natural control.

## Step 2 correctness — PASS

`feasibility.sh` proved a restored process comes back alive and reaches the barrier. That is a
liveness claim, not a correctness one, and the two are not the same: a restored image is still a
reused process — it just reuses a state no prior generation dirtied. `validate-restore.sh` settles
the correctness claim by hashing five generations through the same code path (`MAPX_HASH=1`).

| run | digest | prefabs | loot/biome axis |
|---|---|---|---|
| cold 1337 | `095bbae7…` | 243 | 180 / 51 |
| cold 7777 | `86b0cedf…` | 389 | 270 / 329 |
| restore → 7777 | `86b0cedf…` | 389 | 270 / 329 |
| restore → 7777 (repeat) | `86b0cedf…` | 389 | 270 / 329 |
| restore → 1337 | `095bbae7…` | 243 | 180 / 51 |

All four assertions pass, including the control (`restore→A != restore→B`) that stops the other
three passing vacuously, and the pre-flight that aborts if the two cold boots agree with each other.
Cold boot 1337 also reproduced `095bbae7…` across three independent boots, so cold-boot generation
is deterministic run to run.

### The bug this caught: a checkpoint can bake in a cached map

Before the fix, `restore → 7777` produced a *wrong but perfectly reproducible* world — 373 prefabs
where a cold 7777 makes 389. Neither the image's seed nor the injected one.

`World.Cached` is decided at boot from whether `server/<identity>/proceduralmap.<size>.<seed>.map`
exists, and `ProceduralComponent.ShouldRun` gates on it: a cached world skips generation and runs
only the mesh/finalize tail. A leftover `.map` from an earlier attempt therefore made the barrier
process park with *both* the cached-branch decision and run 0's terrain in `World.Serialization`.
Every restore then loaded the image seed's terrain and ran the tail against the injected seed — a
hybrid world, silently.

The tell was in the stage log, which recorded 11 stages instead of 91: `GenerateTerrainMesh`,
`GenerateRailMeshes`, `GenerateRoadMeshes`, `GenerateWireMeshes`, `GenerateTextures`,
`CollateTrainTracks` — exactly the post-load tail. It was read as a flaky instrument first.

**Operational consequence: an image is only safe to checkpoint if `World.Cached` is false at dump
time.** A production fleet must guarantee that, not assume it — the failure is a wrong map, not a
crash, and it reproduces perfectly, so it would survive any consistency check that only compares
restores against each other.

The barrier was also moved from the first `ProceduralComponent.ShouldRun` to the top of
`InitCoroutine`, because `TerrainMeta.Init` derives `LootAxisAngle`/`BiomeAxisAngle` from
`World.Seed` and runs in between. That is justified by reading and costs ~0.5 GB of image, but it
was **not** what fixed the mismatch and has not been isolated experimentally — the run that moved it
failed identically until the stale `.map` was removed.

### Not proven

Some seeds never finish. Seed 4242 at size 1000 wedges after `Saving World`, in ocean patrol path
generation, with Harmony completely inert — stock game, not the harness. Any fleet built on this
needs a per-seed timeout, and `validate-restore.sh` watches the server log for growth rather than
the clock so a wedged seed is called in ~2 min instead of waiting out a timeout.

## Step 3 truncation — PASS

Snapshot/restore removes the warmup. Truncation attacks what's left: **generation itself, most of
which produces output a seed search never reads.** Per-stage costs are in `../STAGE-GRAPH.md`:

| block | stages | @1000 | @4500 | share @4500 |
|---|---|--:|--:|--:|
| height / biome / topology / splat | #0–4 | 0.1 s | 1.4 s | 0.5% |
| unique env (canyon, lake, oasis) | #5–9 | 0.0 s | 0.8 s | 0.3% |
| **erosion** | #10 | 3.4 s | **65.2 s** | 23.8% |
| rivers | #11–16 | 0.0 s | 8.6 s | 3.1% |
| **monuments + rail + road + power** | #17–49 | 4.0 s | **63.4 s** | 23.1% |
| dungeon base | #50 | 4.9 s | 1.6 s | 0.6% |
| **cliffs + decor** | #51–70 | 6.1 s | **119.6 s** | 43.6% |
| erosion splat + late monuments | #71–78 | 0.8 s | 2.6 s | 1.0% |
| meshes / textures / collate | #79–89 | 0.3 s | 11.2 s | 4.1% |

Three stages are 57% of a size-4500 map: `GenerateErosion` (65 s), `Cliffs Hills Small` (52 s),
`Cliffs Hills` (40 s). Nothing in #51–90 is filterable — coastal rocks, hill cliffs, icebergs, and a
mesh tail that exists only to render and save.

`StageGate` skips stages by index via `MAPX_STAGES` (a keep-set: `0-50`, or `0-50,71-78`). It gates
`ProceduralComponent.ShouldRun`, the pipeline's own gate, so a skipped stage is indistinguishable
from one the game itself declined to run.

### What `compare-truncation.sh` proves

Truncation is only worth anything if the stages *before* the cut are byte-identical either way —
otherwise the search ships false positives, which is worse than being slow because it is invisible.
Measured at size 1000, seed 1337, comparing per-stage map+prefab digests (`MAPX_RERUN_STAGEHASH=1`):

| run | stages | seconds |
|---|--:|--:|
| full | 91 | 30.8 |
| truncated `0-50` | 51 | 20.5 |
| truncated `0-50` (repeat) | 51 | 22.7 |

All three assertions pass — the kept prefix is identical stage for stage, truncation is
deterministic, and the control confirms the gate actually skipped 40 stages. **33% saved at size
1000**, against 36.5% predicted from the stage table; the residual is fixed boot and save cost inside
the measured window. Run-to-run noise on this box is ~10%, so the timing is indicative and the digest
equality is the exact result.

Scaling that same ~90% prediction accuracy to size 4500, where the skipped blocks are 48.6% of
generation, gives **roughly 44% saved, ~1.8×**. That is the arithmetic, not a measurement — the
4500 profile was captured on different hardware and has not been re-run gated.

### Gotcha: the gate index is not the stage index past the first double-`Process` row

`GATE asked=90` against 91 recorded stages. Two components override `PlaceDecorUniform.Process` and
call base, so each fires two `Process` patches while `ShouldRun` fires once — `#40
PlaceWaterTreatmentPipes` and `#81 PlaceJungleVines`, see `../STAGE-GRAPH.md`.

The drift point is size-dependent: at 4500 both base calls fire, so gate and stage index diverge
from `#40` on; at size 1000 `PlaceWaterTreatmentPipes` emits one record only and the drift starts at
`#81`. Any keep-set naming a stage past `#40` must be checked against a `GATE` line rather than
assumed.

### The trap this hit first

The first run passed assertions 1 and 2 and failed the control. Every wait and digest is a grep
against `mapx-rerun/rerun.log`; the wipe failed silently because the file was root-owned from the
CRIU work, so all three runs matched a `DONE` left over from a previous session and "finished"
instantly without generating anything. The script now aborts if the log survives its own wipe.

Same shape as the cached-map bug, and the same lesson: **the control is the only assertion that can
detect an instrument that isn't running.**

## Status

**Step 2 works, and produces correct maps.** Snapshot/restore of a warmed, parked server is viable:
0.93 s restore per candidate against a multi-minute cold start, from a 1.7–2.2 GB image, and the
restored maps are byte-identical to cold boots of the same seeds.

**Step 1 is not green** after ten blockers, and every one of them is state that snapshot/restore
eliminates by construction. Its failure mode is a silently wrong map rather than a crash, and there
is no principled way to know when the audit of Unity global state is complete.

**Step 3 works.** Truncating after #50 is transparent to every stage before it, for a third of
generation at size 1000 and a projected 44% at 4500.

Recommendation: build on steps 2 + 3. Step 1's partial result is still worth keeping — stages 0–49
are proven byte-identical in-process, so a truncated pipeline that stops before `GenerateDungeonBase`
is reusable today without any of this.

### Next: early exit is the larger win

Truncation is a constant factor. The real lever is that **most seeds are rejected by a predicate that
resolves in the first few seconds**, so the cut point should be per-query, not fixed:

| filter | decided after | cumulative @4500 |
|---|---|--:|
| island count, land ratio | #1 `GenerateHeight` | 1.1 s |
| biome percentages | #2 `GenerateBiome` | 1.2 s |
| lakes / canyons / oasis | #9 | 2.2 s |
| rivers | #11 | 9.5 s |
| monument set, count, spacing | #21 `Main Monuments` | 86.4 s |
| rail / road ring | #25 / #33 | ~120 s |
| caves, tunnels | #48 | 139 s |

A seed rejected on biome distribution costs ~1.2 s of generation rather than 274 s. With a funnel
rejecting 95% at the biome gate and taking survivors to #21, mean cost per candidate is ≈6 s against
274 s. `MAPX_STAGES` already expresses the cut; what is missing is evaluating the predicate mid-run
and aborting, rather than choosing the keep-set up front.

Two tiers in production: **search** on the truncated pipeline, **render** the full map only for the
seeds a user actually opens.

## Layout

```
harness/   Harmony mod — the re-run driver, world reset, hashing, CRIU barrier, stage gate
scripts/   rerun.ps1 — deploys, drives a plan, prints the verdict
           compare-truncation.sh — proves a truncated pipeline matches the full one stage for stage
criu/      install + feasibility probe, and the restore-correctness test
```
