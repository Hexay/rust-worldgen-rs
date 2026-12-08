//! The usage text both binaries print.

pub(super) const LAB_USAGE_HEAD: &str = "\
usage:
  worldgen-lab layers --seed N --size N [--out DIR] [--truth SNAPSHOTS] [--dll PATH]
  worldgen-lab erosion --size N --input SNAPSHOTS [--out DIR] [--truth SNAPSHOTS]
                   [--trig burst|burst-fused|double|single] [--threads N] [--report N]
                   [--quirks [no-]csum-pairs,[no-]fma-flux,[no-]fma-water]
                   [--iter-truth FILE] [--iter-hashes FILE]
                   [--dump-iters N,M] [--iter-dumps DIR] [--profile] [--bandwidth] [--domains]
                   [--activity] [--freeze D] [--profile-save FILE] [--profile-baseline FILE]
                   [--erosion cpu|gpu|diff]
  worldgen-lab cost   --size N [--seed N] [--threads N] [--trig ..] [--quirks ..] [--slerp ..]
                   [--profile] [--bandwidth] [--domains] [--activity] [--freeze D] [--mem]
                   [--profile-save FILE] [--profile-baseline FILE] [--erosion cpu|gpu]

  --erosion gpu runs the 512 iterations on CUDA (build with --features gpu-cuda); the default is
  MAPX_EROSION, which is also how generate and chain select it. Falls back to the CPU, with a
  warning, when it cannot. --erosion diff runs both on the same input and names the first iteration
  each of the six arrays diverged at; --quirks then reaches the CPU side only, which is the control.

  cost times the ported stages end to end from (seed, size) alone, with no trace, and prints the
  per-stage wall time and the cumulative cost of rejecting a seed at each exit. Timings only: the
  layout stages run on base layers, not real pre-stage maps. --mem adds mem's table (below).

  --threads defaults to 1; 0 means one per core. Output is identical either way — every
  erosion pass writes only its own index, so chunking changes no arithmetic.

  --profile adds a per-pass time table summed over the 512 iterations — the split inside the
  stage that `cost`'s per-stage table cannot show. Also accepted by `cost`. The ns/elem column
  is the one that says whether a pass is vectorised: ~0.1 means yes, 15+ means a scalar chain
  of divides. --profile-save FILE records the table; --profile-baseline FILE compares against
  a recorded one and adds a speedup column, which is how an A/B optimisation run is scored.

  --bandwidth adds GB moved, GB/s, and `of ceil` — the pass's share of a STREAM triad measured on
  the same pool in the same run. ns/elem says whether a pass is vectorised; this says whether that
  could still matter. A pass near 100% of ceiling is DRAM-bound and only less traffic will help it;
  over 100% means it is already served from cache and there is nothing to win. Implies --profile.
  NOT implied by it: the probe allocates 192 MB, so a run also measuring peak memory must omit it.

  --domains scans the arguments `transport` casts to `i32` over every cell of every iteration and
  reports their range. C#'s `(int)` is `cvttss2si` and Rust's `as i32` saturates, so the two agree
  only while the argument stays inside `i32`; this is what says whether it does. It also reports the
  row hop `DT * velocity` carries, with a histogram — the one read radius here that the data sets
  rather than the source. Also accepted by `cost`. A whole extra pass per iteration — a diagnostic
  run of its own, not something to leave on.

  --activity counts the cells, rows and worker bands the sweep left bit-identical, per iteration.
  It prices every region-skipping idea at once: a skip can only ever avoid work on a band nothing
  moved, so the inert-band share is the ceiling on all of them. An upper bound, not an estimate —
  height standing still does not mean the water, sediment, velocity and flux under it did. A whole
  extra comparison pass per iteration. The 64B-line row is the one that prices a real skip.

  --freeze D stops the sweep and transport entering cells D metres under the ocean, where erosion
  provably cannot cut (min_height is the cell's own height below sea level). ~28% of the traffic at
  size 4500, height bit-identical. It does move water/flux/velocity, which the stage never returns,
  so score it on `height EXACT` and the `height f32 fnv` line — the six-array fixture fails under it
  by design. See docs/perf/PERF-EROSION.md §18.

  worldgen-lab mem    --size N

  mem is cost's counterpart for bytes: a per-array footprint, largest first, declared from the size
  alone so a size this machine cannot run is still answerable. The note column says which arrays are
  structural and which are targets. `cost --mem` prints the same table for a real run and adds an
  unattributed row — measured peak minus declared — which is what catches an array nobody listed.
  That row needs the tracking allocator: build with --features memprofile.

  worldgen-lab rivers --size N --input SNAPSHOTS [--truth SNAPSHOTS] [--slerp native|nlerp]
                   [--dll PATH]

  rivers is GenerateRiverLayout, the only layout stage that needs neither the monument list
  nor its seed argument. --truth diffs against the probe's paths.bin/paths.json.

  worldgen-lab normals --size N --input SNAPSHOTS --truth normals.bin [--report N] [--slerp ..]

  normals scores GetInterpolatedNormal against the probe's normals.bin pairs and calibrates the
  residual.

  worldgen-lab heights --size N --input SNAPSHOTS --truth heights.bin

  heights scores GetHeight against MAPX_HEIGHT_TRACE's pairs. Neither paths.json nor normals.bin
  can stand in: the path dump is post-Smoothen/Resample and the walk sinks y toward the terrain
  rather than assigning GetHeight, so neither holds a raw height sample.

  worldgen-lab walk   --size N --input SNAPSHOTS --truth heights.bin

  walk replays every river walk against the same trace, read as a position stream rather than as
  height pairs: GenerateRiverLayout calls GetHeight once per step, so heights.bin records the walk
  raw, before Smoothen and Resample. Reports the first divergent step per walk.

  worldgen-lab replay --seed N --size N --trace TRACEDIR --order N

  replay runs one PlaceMonuments instance and diffs its whole draw stream against the trace's.
  Nothing after the decor components draws, so the stream is a complete oracle for the candidate
  generator, SpawnFilter, GetHeight and ApplyDecorComponents — without OBB or GJK.

  worldgen-lab stage  --order N --trace TRACEDIR --size N [--seed N] [--claims] [--out DIR]
                   [--profile]

  stage runs ONE ported stage against its captured boundary — the -in snapshot at that order in,
  the -out snapshot as truth — so a stage can be ported without every stage before it also being
  ported. The class comes from the trace's stages.jsonl, never from the order: order is a property
  of the capture and shifts with world size (CollateTrainTracks is 353 at size 1000, 6425 at 4500).
  An unported class reports \"not ported\" and exits 0; a port that writes no layer is a failure,
  not a pass.

  --claims also runs the stage's World.AddPrefab claim and prints it. Off by default because stage
  does not score that claim and PlaceMonuments has to run its whole 8 x 10000 search to produce one —
  which verify.ps1, driving stage once per order, would pay for at every monument instance. Use it to
  see WHICH monuments an instance picks; `chain` always computes them, since its emit needs them.";

pub(super) const MAIN_USAGE: &str = "\
usage:
  worldgen chain   --trace TRACEDIR --size N [--seed N] [--from N] [--order N] [--input SNAPSHOT]
                   [--no-patch] [--no-score] [--truth FILE.map] [--out FILE.map] [--report N]
                   [--profile] [--threads N]

  chain is `stage` composed: every ported stage in capture order, each reading the PREVIOUS stage's
  output instead of its own captured `-in`. `stage` is error-resetting by construction, which is why
  so many rows at size 1000 prove nothing — where the game moved no layer, an identity port scores
  bit-exact. Five outcomes, and the distinctions are the point:

    ok        matched on a boundary that actually moved — a real chained pass
    IDENTITY  matched, but -in and -out are byte-identical, so an identity port would too
    UNSCORED  ran on chained state with no -out to compare against
    DRIFT     a layer the stage CLAIMED is wrong — blame this stage
    STALE     the claims are right, but a layer it did not claim disagrees — blame upstream

  DRIFT and STALE are separate because comparing only claimed layers misses a wrong layer that no
  later stage claims, and in a driver whose whole point is state integrity that rides silently to
  the end of the walk. Patches — orders re-seeded from the capture because the stage is unported,
  untestable or errored — are counted apart: the port makes a map from a seed unaided exactly when
  that count reaches zero. Only the seven `Context` maps and the path dumps are threaded; spawns and
  `landmarks.json` come from the capture, so a monument in the wrong place shows up here only once
  it moves a layer.

  Run it on the RICHEST trace or the result is about the trace: a patched stage hands the next one
  the game's own state, so a capture missing enough capabilities reports no drift for that reason
  alone. The banner printed before the first row says how many capabilities the trace is missing.

  --truth FILE.map substitutes the CHAINED layers into the game's own .map for this seed and size
  and requires the bytes back. `mapfile --trace` already does that with the CAPTURE's layers; this is
  the same check with the port's own output — the difference between emitting *a* map and emitting
  *this* map. --out writes the result. The layers and the paths are the chain's own; what the
  reference still supplies is printed on every run, and each item is a piece of seed -> .map that is
  not finished:

    prefabs       792 at size 1000; the chain threads no spawn accumulator yet
    hierarchy     one int per path. The game assigns it in the layout stage, per-boundary paths.json
                  omits it, so path::dump::hierarchy_by_name reads the run-level dump — CAPTURE-GAPS
    timestamp_ms  DateTimeOffset.Now at save time. Not derivable from a seed by anything

  Paths are matched to the file BY NAME, not by position: the port generates strictly more paths than
  the map keeps (4 rivers at size 1000 that never appear), and the walk never observes AddPath order,
  so only the file can say which paths and in what order. A name the chain cannot supply fails.

  --from N starts at that order, seeded from its own `-in`. A full 4500 walk is ~10 minutes and gets
  killed before its summary line, so the tail is only reachable in a second run — the decor and cliff
  tier past order 98 had never been chained at all until it was. It is no less honest than a full
  walk, since every patch re-seeds from the capture anyway, but the chain below the start is only as
  deep as the run: a clean --from 99 says that tier composes among itself, not that the port
  generated a world.

  --order N stops after that order. --input overrides the genesis snapshot. --no-patch never
  re-seeds, so one divergence propagates into every later stage — which is both how far a wrong
  answer really reaches, and the only way a poisoned genesis survives to prove the detector works
  (order 1 patches on every trace here, and its resync would otherwise restore truth immediately).
  The control:  chain --input snapshots/347-GenerateCliffTopology --no-patch --order 9  must go red.
  A green run is only evidence if the red one was demonstrated.

  --no-score runs the walk without comparing any layer to the capture. The stages still run
  and unimplemented ones are still patched from the boundary, so the same world is built — what goes
  away is the scorer, which reads 10.57 GB per map at size 4500. For measuring generation throughput,
  where that transfer is harness traffic a production run would never pay. It checks nothing: the
  verdict line says so, and a timing run is not a result.

  worldgen generate --seed N --size N [--schedule TRACEDIR] [--rules TRACEDIR] [--out FILE.map]
                    [--partial] [--timestamp MS] [--snapshots SNAPSHOTS] [--threads N] [--profile]
  worldgen doctor   [--size N]

  generate is the worker driver: every ported stage in schedule order from (seed, size), reading NO
  world capture. chain walks a capture and scores each boundary against it; there is nothing here to
  score against, so a stage either runs or names the file it wanted, and the summary is an inventory
  of what still ties the port to a trace. It is expected to be incomplete — see docs/deploy/WORKER-PLAN.md.

    ok          ran on the previous stage's output
    not ported  no registry entry
    NEEDS       the implementation exists and could not run; the message names what is missing

  Without --schedule, generate reads the build's artefacts and bakes: artefacts/<build>/ (task
  artefacts) and bakes/<build>/ (task bake), <build> being RUST_SERVER_DIR's installed buildid
  (MAPX_BUILD overrides; MAPX_ARTEFACTS and MAPX_BAKES move the roots). It refuses before the first
  stage when any is missing; doctor prints the same checks with the command that fixes each.

  --schedule supplies the stage sequence, read from a trace's stages.jsonl. Only the class,
  Description, seed OFFSET and scene fields are taken, and all four are static per build — identical
  across every captured size and seed, docs/guides/QUICKSTART.md \"Sizes\". Orders are NOT carried
  over: they are a running record counter that moves with the world.

  --rules points at a rules trace and decides where the work directory is created — as a SIBLING of
  it, because monument::rules::locate and assetrules::locate search beside and under the trace they are
  given. MAPX_RULES_TRACE and MAPX_ASSET_RULES name a source outright instead; every variable is in
  docs/guides/ENVIRONMENT.md. With none of them every rule lookup fails, which is a legitimate run:
  it reports the rules dependency rather than satisfying it.

  --out writes the .map and REFUSES when the result would not be this seed's world — paths cannot be
  serialised from scratch, since PathData.hierarchy is unported and chain --truth takes it from a
  reference. --partial writes it anyway and prints INCOMPLETE per reason. A map missing a placer's
  output is a valid container describing a world the game would never generate, and nothing
  downstream of here could tell.";

pub(super) const LAB_USAGE_MAPFILE: &str = "  worldgen-lab mapfile --input FILE.map [--trace TRACEDIR] [--out FILE.map]

  mapfile round-trips a .map the game wrote: read it, re-serialise it with the port's writer, and
  compare bytes. Self-validating, so it needs no new game run. With --trace it also substitutes the
  six GenerateTextures layers from the trace's final snapshot before re-serialising, which is the
  claim that the pipeline can emit a map rather than only copy one. --out writes the result, so the
  same command is both the oracle and the emitter.

  --profile on `stage` prints the per-phase split INSIDE the stage, the same way it works for
  `erosion`. Stages opt in by wrapping a phase in `ctx.profile.time_over(name, cells, ..)`; the
  wrapper is a no-op when the flag is absent, so the calls stay in permanently. Worth reaching for
  before optimising anything: the split has twice now contradicted the obvious guess about where a
  stage's time goes — `GenerateErosionSplat`'s angle sweep is 4% of it, not the bulk.";

pub(super) const SHARED_NOTES: &str = "  Every command also accepts --dll PATH (RustNative.dll; default under $RUST_SERVER_DIR),
  --position-y F (the terrain's world y), --rules TRACEDIR, and --slerp/--narrow-normals for the
  commands that sample the terrain.

  Stages run their chunked sweeps on every core regardless of --threads, because a stage's split
  writes only its own index and so cannot move a bit.";

pub(super) const LAB_USAGE_TAIL: &str = "  worldgen-lab gjk    --out gjk-in.bin
  worldgen-lab gjk    --input gjk-in.bin --truth gjk-out.bin

  gjk poses designed OBB pairs for MAPX_GJK_TRACE to answer in-game, then scores OBB.SqrDistance
  against the replies. It needs no world at either end — the boxes are constructed, so any running
  server can answer them.

  worldgen-lab raycast --trace PROCOBJ-TRACE --out ray-in.bin
  worldgen-lab raycast --input ray-in.bin --truth ray-out.bin

  raycast poses designed meshes and casts for MAPX_RAYCAST_TRACE (probe-run -RaycastInput) and
  scores MeshCollider.Raycast's distance, point and triangle against the replies.

  worldgen-lab placements --input placements.bin [--truth GUID] [--coverage GUIDS]
  worldgen-lab placements --out BUNDLE

  placements verifies the TerrainPlacement texture bake: every entry is decompressed and checked
  against the checksum the producer recorded, and the widest one is reported in full. --truth takes
  one asset guid instead. --coverage takes a FILE of guids and answers present/absent for each one
  — use it rather than grepping this command's output, which prints a sample entry and not an index,
  so a grep for a guid reports \"absent\" for every guid including the present ones. --out prints
  where a given bundle's bake belongs. See docs/guides/PLACEMENT-BAKE.md.

  worldgen-lab trace  --trace TRACEDIR

  trace prints what a capture can answer before a command spends an hour finding out, and exits
  with the number of missing capabilities so a sweep can gate on it rather than parsing the text.
  chain prints the same audit as its own header.

  worldgen-lab cook-convex --input BAKE/height_maps.json   (--features physx)

  cook-convex runs PhysX's own convex cooking over every mesh a convex MeshCollider uses and writes
  convex_hulls.json beside the bake; the stage refuses a convex collider without it.

  --iter-truth takes the probe's erosion/iterations.txt (MAPX_EROSION_TRACE=hash) and
  reports the FIRST iteration whose height array diverged, rather than only the final map.
  --dump-iters then diffs those iterations cell by cell against the probe's
  erosion/height-NNN.bin (MAPX_EROSION_TRACE=dump=N).

  --truth/--input accept a trace's snapshots/ directory or a single snapshot dir.
  erosion --input resolves to the snapshot taken immediately before GenerateErosion.";
