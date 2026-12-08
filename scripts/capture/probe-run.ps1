<#
.SYNOPSIS
Deploys the probe, generates a world, collects the trace, and audits what it captured.

.DESCRIPTION
The other half of the lockstep loop: `verify.ps1` says which stages still match, this produces the
trace it says it against. Automates the runbook in docs/spec/PORT-SPEC.md §8 and closes its two silent
failure modes.

  Stale identity. A reused identity has a cached .map, so WorldSetup skips generation entirely and
  the trace comes out empty rather than wrong. The identity is generated fresh per run.

  Forgotten environment variable. Each trace artefact is produced by one variable; miss it and the
  stage merely reports SKIP in the blame table, which reads like "not ported yet". Every variable is
  set from one profile here, and the audit at the end names the variable behind anything missing.

Writes hundreds of MB per run at size 4500, and leaves a server identity directory behind.

.EXAMPLE
pwsh -File scripts/capture/probe-run.ps1 -Seed 1337 -Size 4500
pwsh -File scripts/capture/probe-run.ps1 -Seed 12345 -Size 1000 -Verify

.EXAMPLE
Monument capture — the pre-placement-map instances, stopped after the last one:

pwsh -File scripts/capture/probe-run.ps1 -Seed 1337 -Size 4500 -Name 4500-1337-ue `
    -MonumentFolders unique_environment/canyon,unique_environment/jungle,unique_environment/lake,unique_environment/oasis `
    -MonumentOrders 13,15,17,19
#>
param(
    [Parameter(Mandatory)][int]$Seed,
    [Parameter(Mandatory)][int]$Size,
    [string]$ServerDir = $(. "$PSScriptRoot/../paths.ps1"; $RustServerDir),
    [string]$Name,
    [int]$SampleCount = 2000000,
    [int]$TimeoutMinutes = 20,
    # Monument capture: the PlaceMonuments ResourceFolders to record draws and scores for, and the
    # stage orders they run at. A capture stops at the last order rather than running to completion,
    # so it holds the monument streams but no world dump — hence a trace of its own.
    [string[]]$MonumentFolders,
    # Taken as strings and split below rather than as [int[]]: through `pwsh -File` every argument
    # arrives as a string, and "13,15,17,19" coerces to the single int 13151719 — PowerShell reads
    # the commas as digit-group separators — which would snapshot nothing and wait forever for an
    # order that never comes.
    [string[]]$MonumentOrders,
    [int]$MonumentLimit = 200000,
    # Dump the environment volume set and every EnvironmentManager.Check, so a monument replay can
    # evaluate CheckEnvironmentVolumes instead of over-accepting. Turns Caves @99 from
    # 3,475 / 111,692 into 111,692 / 111,692. Costs a ~181 MB checks dump at 4500 and has exhausted
    # memory mid-run, so ask for it deliberately and put fewer orders in that capture.
    [switch]$EnvVolumes,
    # The 32 floats TerrainPlacement.Apply is handed per placement — Matrix4x4.TRS and its Unity
    # `inverse`, which is the whole of the Mountains residual (CAPTURE-GAPS, COVERAGE §1). `*` for
    # every placement, or a comma-separated list of substrings matched against the placement's
    # prefab path — `mountain` is what a Mountains capture wants.
    #
    # Combines with any profile below rather than being one of its own: the residual needs it on a
    # -MonumentFolders run, the substation instances would want it on an -AllStages run.
    [string]$PlacementMatrix,
    # Row cap for PlaceMonumentsRoadside's per-candidate gate stream (probe/RoadsideTrace.cs).
    # Orthogonal like -PlacementMatrix; pair it with -Snapshot PlaceMonumentsRoadside -StopAfterOrder.
    [int]$RoadsideTrace,
    # Every spawn's rotation as handed, after AddPrefab's euler round trip, and as the Transform
    # stored it — raw bits (probe/SpawnRotationTrace.cs). Orthogonal; pair it with -ProcObj.
    [switch]$SpawnRotation,
    # Every road/rail A* costmap as raw int32 (probe/CostmapTrace.cs). Orthogonal; pair it with
    # -Snapshot <layout stage> -StopAfterOrder.
    [switch]$CostmapTrace,
    [int]$SettleSeconds = 15,
    # GJK oracle: a gjk-in.bin of designed box pairs, answered in-game. The answers come from the
    # first stage prefix, so this run is killed within seconds rather than generating a world.
    [string]$GjkInput,
    # Raycast oracle: a ray-in.bin of designed meshes and casts (probe/RaycastTrace.cs), answered
    # in-game like -GjkInput. The input is copied into the trace beside its answers.
    [string]$RaycastInput,
    # Quaternion oracle: a quat-in.bin of designed LookRotation/multiply/Euler records
    # (probe/QuatTrace.cs). Same shape as -RaycastInput.
    [string]$QuatInput,
    # Asset survey: dump every monument prefab in every folder, WITH its rule arrays. Leaving
    # MAPX_MONUMENT_FOLDER unset is what makes every folder resolve rules rather than just the one
    # under study — it costs an attribute warmup of ~2s per prefab, so this is the slow profile and
    # is worth running at size 1000. Answers "which prefab carries a TerrainFilter", which is the
    # blocker behind PLACEMENT-SPEC §5 rows 2, 6 and 7.
    [switch]$MonumentSurvey,
    # Procedural-object raycast oracle: N AddToHeightMap objects, with mesh, localScale chain and
    # the game's per-cell PhysX answers. "20" is the size-1000 corpus; "24/300" takes every 300th of
    # 4500's 6907 so the sample reaches the road and rail meshes. See the -ProcObj branch.
    [string]$ProcObj = '',
    # With -ProcObj: "x,z;x,z;..." world positions of AddToHeightMap objects to capture on top of the
    # stride sample — the objects a port's residual names. See ProceduralObjectTrace.Targets.
    [string]$ProcObjAt = '',
    # With -ProcObj: also every AddToWaterMap (rivers, lakes, pools) — probe/ProceduralWaterTrace.cs.
    [switch]$ProcObjWater,
    # Asset survey, wider: the placement rules for EVERY prefab the run loads, not only the folders
    # a monument placer names. That is what the object placers and the dungeon folders need, and no
    # capture held it — see CAPTURE-GAPS §6. Static per prefab, so one run answers for every trace;
    # snapshots are deliberately off, since this profile is about the asset library and not a world.
    [switch]$AssetRules,
    # Cliff and decor placers: the prefab rules for every decor/* folder, plus the reject/accept
    # funnel inside each placer stage. Runs to completion — the placers span orders 109 to 155 and
    # the last of them is nearly the last thing worldgen does.
    #
    # NOT combinable with a timing run. The counters are Harmony postfixes on methods called tens
    # of millions of times, so every stage `ms` in this trace is inflated; take timings from an
    # -AllStages trace and ratios from this one.
    [switch]$Placers,
    [switch]$AllStages,
    # Targeted snapshot capture: MAPX_SNAPSHOT verbatim ("GenerateRailLayout@51,GenerateRoadLayout@71"),
    # stopped after -StopAfterOrder. For closing a named stage when the disk will not hold a whole
    # pipeline — an -AllStages trace at 4500 is 13.5 GB, six stage boundaries are under 1 GB.
    [string]$Snapshot,
    # The stage order to stop after. Required with -Snapshot: without it the run continues to
    # WorldSerialization.Save, which is the whole cost this profile exists to avoid.
    [int]$StopAfterOrder,
    # Everything -AllStages captures, plus everything -Placers captures, plus the monument draw and
    # score streams and the full prefab rules, from ONE run. See the branch below for why the three
    # were ever exclusive and what makes combining them safe.
    #
    # A -Full trace's `ms` fields are NOT timings: MAPX_PLACER_COUNTERS postfixes methods called tens
    # of millions of times and MAPX_MONUMENT_TRACE hooks every SeedRandom draw in the pipeline. Take
    # timings from an -AllStages trace.
    [switch]$Full,
    # GenerateDungeonGrid @49 alone, run to completion. Neither neighbouring profile fits: -Snapshot
    # captures the boundary but stops before WorldSerialization.Save, and phase 7's replacements are
    # only observable in prefabs.json; -Full produces it but costs 13.5 GB and the counter overhead
    # at 4500, which is what this profile exists to avoid.
    #
    # Rails only exist at 4500, so phase 7 is unreachable at 1000 and this is a size-4500 profile.
    [switch]$DungeonGrid,
    # The game's .map and the stage schedule, nothing else: a new mapcheck world. Moves the .map into
    # the trace and deletes the server identity.
    [switch]$MapOnly,
    # Custom-settings captures, orthogonal to the profile (docs/guides/CUSTOM-CAPTURES.md): a WorldConfig
    # JSON passed as +world.configfile, and a mapx-overrides/1 file the probe applies (MAPX_OVERRIDES).
    [string]$WorldConfig,
    [string]$Overrides,
    # MAPX_EROSION_TRACE for the default profile; 'hash,dump=0' adds iteration 0's arrays for `--dump-iters 0`.
    [string]$ErosionTrace = 'hash',
    [switch]$Verify,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$repo = Resolve-Path "$PSScriptRoot/../.."
if (-not $Name) { $Name = "$Size-$Seed" }

# $IsLinux is undefined under Windows PowerShell 5.1, which reads as false — the Windows name.
$exe = Join-Path $ServerDir $(if ($IsLinux) { 'RustDedicated' } else { 'RustDedicated.exe' })
$harmony = Join-Path $ServerDir 'HarmonyMods'
$identity = "mapx-$Size-$Seed-" + (Get-Date -Format 'yyyyMMddHHmmss')
# Keyed on $identity, which carries a timestamp, and mirrored into the probe as MAPX_RUN_NAME below.
# Keying it on $Name instead was only conditionally safe: $Name defaults to "$Size-$Seed", so two
# sessions that both omitted -Name shared one staging directory and the Remove-Item below deleted
# the other's live capture. This is staging only — the collect step still moves it to traces/$Name,
# so the layout under traces/ is unchanged. See Trace.EnsureRunDir: both sides must agree on it.
$runDir = Join-Path $harmony "mapx-trace/$identity"
$log = Join-Path $repo "traces/$Name-server.log"

if (-not (Test-Path $exe)) { Write-Error "no RustDedicated.exe at $exe"; exit 1 }

# -Full pays for the snapshots, the rule dump AND the counter overhead in one run, so 20 minutes is
# not enough at 4500. Only when the caller did not ask for a specific budget.
if ($Full -and -not $PSBoundParameters.ContainsKey('TimeoutMinutes')) { $TimeoutMinutes = 180 }
# Cheap in disk but not in time: it still runs the whole pipeline to Save, which is ~45 min at 4500.
if ($DungeonGrid -and -not $PSBoundParameters.ContainsKey('TimeoutMinutes')) { $TimeoutMinutes = 90 }

if ($Snapshot -and $StopAfterOrder -le 0) {
    Write-Error "-Snapshot needs -StopAfterOrder: without a stop the run continues to WorldSerialization.Save, which is the cost this profile exists to avoid"
    exit 1
}
if ($StopAfterOrder -gt 0 -and -not $Snapshot) {
    Write-Error "-StopAfterOrder is only meaningful with -Snapshot"
    exit 1
}

$monument = $MonumentFolders -and $MonumentOrders
if ($MonumentFolders -xor $MonumentOrders) {
    Write-Error "-MonumentFolders and -MonumentOrders go together: the folders scope the streams, the orders decide the snapshots and where to stop"
    exit 1
}

# Split whether the caller passed a real array or one comma-joined string; see the param comment.
# Into fresh variables, not back into the params: assigning ints to a [string[]] param converts them
# back to strings, and `Measure-Object -Maximum` over strings would make "9" the max of 9,13,17.
$folders = @($MonumentFolders | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
$orders = @($MonumentOrders | ForEach-Object { $_ -split ',' } | Where-Object { $_ } | ForEach-Object {
    $order = 0
    if (-not [int]::TryParse($_.Trim(), [ref]$order) -or $order -lt 0 -or $order -gt 500) {
        Write-Error "-MonumentOrders: '$_' is not a stage order in 0..500"
        exit 1
    }
    $order
})

# Each variable and the blame-table stages that go dark without it.
if ($GjkInput) {
    $GjkInput = (Resolve-Path $GjkInput).Path
    $profileVars = @{ MAPX_GJK_TRACE = $GjkInput }
    $artefacts = [ordered]@{ 'gjk-out.bin' = 'MAPX_GJK_TRACE'; 'gjk-in.sha256' = 'MAPX_GJK_TRACE' }
} elseif ($RaycastInput -or $QuatInput) {
    # Designed-input oracles: answered at the first stage prefix, input copied beside the answers.
    $oracle = if ($RaycastInput) { @{ In = $RaycastInput; Var = 'MAPX_RAYCAST_TRACE'; Stem = 'ray' } }
              else { @{ In = $QuatInput; Var = 'MAPX_QUAT_TRACE'; Stem = 'quat' } }
    $oracle.In = (Resolve-Path $oracle.In).Path
    $profileVars = @{ $oracle.Var = $oracle.In }
    $artefacts = [ordered]@{ "$($oracle.Stem)-out.bin" = $oracle.Var; "$($oracle.Stem)-in.bin" = $oracle.Var }
} elseif ($Full) {
    # WHY THE THREE PROFILES WERE EXCLUSIVE, AND WHY THIS ONE IS SAFE.
    #
    # Nothing enforced the exclusion but the if/elseif chain in this script. Every probe module is
    # gated by its own env var and installed independently in StagePatches.Run's isolated loop, and
    # no two of them patch the same method. The stated reasons were cost, not correctness:
    #   -Placers   "No MAPX_SNAPSHOT: every map these stages read is already captured by -AllStages"
    #   -AllStages "MONUMENT_RULES=0 is not optional at this scale" — 1 GB rewritten per stage
    #   -Placers   "NOT combinable with a timing run" — the counters inflate every stage's ms
    #
    # The observer-effect question was the one that could have made it permanent, and it is answered
    # by measurement, not by reading:
    #   - Every one of the seven final layers and prefabs.json are BYTE-IDENTICAL across
    #     1000-12345-placers (-Placers) and 1000-12345-all{,2,2b}/-envvol (-AllStages). world.json
    #     differs only in the per-run identity string.
    #   - height/biome/topology/splat/placement at orders 13/15/17/19 are BYTE-IDENTICAL between
    #     4500-1337-all2 (-AllStages) and 287-ue-1337-4500 (draw + score streams, full rules), same
    #     build, same day. landmarks.json differs only by a `pathConnects` key the later probe added.
    # None of these patches consumes randomness or mutates state: MonumentTrace's prefix copies the
    # seed by value, MonumentScoreTrace's transpiler only loads locals already on the stack, and the
    # PlacerCounters postfixes take no arguments.
    #
    # MAPX_MONUMENT_FOLDER does triple duty — it scopes MonumentDump's rules, MonumentTrace's draw
    # stream and MonumentScoreTrace's score stream — so listing every folder here is what turns the
    # rules on and the streams on together. Every PlaceMonuments ResourceFolder in the build, plus
    # the three folders the other two monument placers use, which pay for rules but draw no stream
    # (StageScope only enters on PlaceMonuments). Read off 4500-1337-all2/stages.jsonl; a folder
    # added by a future build shows up as a MISSING draw stream in the -Full audit below.
    $monumentFolders = @(
        'mountain'
        'unique_environment/canyon', 'unique_environment/jungle'
        'unique_environment/lake', 'unique_environment/oasis'
        'monument/harbor', 'monument/fishing_village'
        'monument/military_bases', 'monument/arctic_bases'
        # Main Monuments @43 declares all four in one ResourceFolder; StageScope.WantsAny splits it.
        'monument/xlarge', 'monument/large', 'monument/medium', 'monument/small'
        'tunnel-entrance'
        'monument/tiny', 'monument/jungle_ruins', 'monument/swamp', 'monument/ice_lakes'
        'monument/cave', 'monument/underwater_lab', 'monument/lighthouse'
        'monument/roadside', 'monument/offshore', 'monument/maintainables'
    )
    # -MonumentFolders narrows it — the rules are ~1 GB of JSON for the full set and are rewritten
    # after every monument stage, so scoping them to the instances under study is the cheap run.
    if ($folders.Count -gt 0) { $monumentFolders = $folders }

    $profileVars = @{
        MAPX_SNAPSHOT         = '*'
        MAPX_SNAPSHOT_FULL    = '1'
        MAPX_SNAPSHOT_DEDUP   = '1'
        MAPX_MONUMENT_DUMP    = '1'
        # The one -AllStages default this profile reverses, and the reason it costs an extra ~1 GB.
        MAPX_MONUMENT_RULES   = '1'
        MAPX_MONUMENT_FOLDER  = ($monumentFolders -join ',')
        MAPX_MONUMENT_TRACE   = "$MonumentLimit"
        MAPX_MONUMENT_SCORE   = "$MonumentLimit"
        MAPX_DECOR_DUMP       = '1'
        MAPX_PLACER_COUNTERS  = '1'
        MAPX_DUNGEON_DUMP     = '1'
        MAPX_ENV_VOLUME_DUMP  = '1'
    }
    $artefacts = [ordered]@{
        'snapshots'                = 'MAPX_SNAPSHOT'
        'terrain.json'             = 'MAPX_SNAPSHOT'
        'monuments.json'           = 'MAPX_MONUMENT_DUMP'
        'decor.json'               = 'MAPX_DECOR_DUMP'
        'placer-counters.json'     = 'MAPX_PLACER_COUNTERS'
        'dungeonrules.json'        = 'MAPX_DUNGEON_DUMP'
        'dungeon.json'             = 'MAPX_DUNGEON_DUMP'
        'env_volumes.json'         = 'MAPX_ENV_VOLUME_DUMP'
        'env_volume_checks.json'   = 'MAPX_ENV_VOLUME_DUMP'
        'prefabs.json'             = 'always — the placed decor, which is what a port is scored against'
        'statics.json'             = 'always — the class-level constants every placement stage needs'
        'stages.jsonl'             = 'always — and the only source of the real per-stage order'
        'stages.json'              = 'always — its absence means worldgen never ran'
        'number-format.json'       = 'always — the negative-zero self-test payload'
    }
} elseif ($DungeonGrid) {
    # One boundary pair, both dungeon dumps, and a run that reaches Save.
    #
    # DEDUP off for the reason spelled out in the -Snapshot branch below: with a sparse list the
    # "-in" pointer spans every skipped map-writing stage. FULL on because the stage's placement
    # gates read alpha and water.
    #
    # The snapshot is what carries paths.json — PathDump.Write runs per boundary, and phase 7's
    # rail distance needs TerrainMeta.Path.Rails as it stood at order 49, not the final set.
    #
    # ENV_VOLUME_DUMP is not optional here: phase 6 spawns hundreds of volumes that phase 7 then
    # gates against, and no snapshot records scene colliders.
    $profileVars = @{
        MAPX_SNAPSHOT         = 'GenerateDungeonGrid'
        MAPX_SNAPSHOT_FULL    = '1'
        MAPX_MONUMENT_DUMP    = '1'
        MAPX_MONUMENT_RULES   = '0'
        MAPX_DUNGEON_DUMP     = '1'
        MAPX_ENV_VOLUME_DUMP  = '1'
    }
    $artefacts = [ordered]@{
        'snapshots'                = 'MAPX_SNAPSHOT'
        'terrain.json'             = 'MAPX_SNAPSHOT'
        'monuments.json'           = 'MAPX_MONUMENT_DUMP'
        'dungeonrules.json'        = 'MAPX_DUNGEON_DUMP'
        'dungeon.json'             = 'MAPX_DUNGEON_DUMP'
        'env_volumes.json'         = 'MAPX_ENV_VOLUME_DUMP'
        'env_volume_checks.json'   = 'MAPX_ENV_VOLUME_DUMP'
        'prefabs.json'             = 'always — and the only artefact phase 7 can be scored against'
        'statics.json'             = 'always — the class-level constants every placement stage needs'
        'stages.jsonl'             = 'always — and the only source of the real per-stage order'
        'stages.json'              = 'always — its absence means worldgen never ran'
        'number-format.json'       = 'always — the negative-zero self-test payload'
    }
} elseif ($Snapshot) {
    $stopOrder = $StopAfterOrder
    # A few named boundaries, stopped as soon as the last one is captured.
    #
    # MAPX_SNAPSHOT_DEDUP IS DELIBERATELY OFF, AND MUST STAY OFF HERE. Dedup writes a stage's "-in"
    # as a same-as.txt pointer to the last output it captured, on the claim that only ShouldRun runs
    # between an After and the next Before. That claim holds for MAPX_SNAPSHOT='*' and for nothing
    # else: with a sparse list, Snapshots.Dump's `_lastOut` is the last WANTED stage, not the last
    # stage, so "067-GenerateRoadRing-in" would point at "051-GenerateRailLayout" with sixteen
    # map-writing stages in between. The pointer is not checked when it is read — it is followed —
    # so the result is a stage scored against terrain from thirty orders earlier, reported as a
    # clean pass or a baffling failure with nothing naming the cause.
    #
    # FULL stays on: water and alpha are 64 MB a boundary at 4500, which is affordable for a handful
    # of them, and a loader that wants a layer the capture skipped fails the whole run.
    #
    # MONUMENT_RULES=0 — the prefab library's pathConnects, bounds and ids are what the layout
    # stages need and they are free; the rule arrays are ~1 GB rewritten per monument stage.
    $profileVars = @{
        MAPX_SNAPSHOT         = $Snapshot
        MAPX_SNAPSHOT_FULL    = '1'
        MAPX_MONUMENT_DUMP    = '1'
        MAPX_MONUMENT_RULES   = '0'
    }
    $artefacts = [ordered]@{
        'snapshots'      = 'MAPX_SNAPSHOT'
        'terrain.json'   = 'MAPX_SNAPSHOT'
        'monuments.json' = 'MAPX_MONUMENT_DUMP'
        'stages.jsonl'   = 'always — its absence means worldgen never ran'
        # Numbers.SelfTest writes this into the run directory as proof the writer records the sign
        # of a zero. Trace.Init throws without it, so its absence means the probe never loaded.
        'number-format.json' = 'always — the negative-zero self-test payload'
    }
} elseif ($ProcObj) {
    # The PhysX oracle for ProcessProceduralObjects' AddToHeightMap half: per object, the collider's
    # mesh, the localScale chain, and the game's own per-cell raycast answers. Runs to completion —
    # the real Process is order 172, and the order-1 call has nothing to observe.
    #
    # SCOPE IT. 6907 objects at 4500 is millions of records. No MAPX_SNAPSHOT: this profile is about
    # the raycast in isolation, and the layer boundary is scored from an -AllStages trace.
    #
    # At 4500 pass a STRIDE ("24/300"). The objects arrive in creation order and every decor placer
    # runs before the mesh stages, so a first-N sample at that size is all decor rocks — each with a
    # DecorScale of 0.75-0.93, which is exactly the case the size-1000 corpus already covers. The
    # road and rail meshes are the identity-transform case and the only sample that separates a
    # wrong triangle test from wrong handling of a scaled mesh.
    $profileVars = @{ MAPX_PROCOBJ_TRACE = "$ProcObj" }
    if ($ProcObjAt) { $profileVars['MAPX_PROCOBJ_AT'] = $ProcObjAt }
    $artefacts = [ordered]@{
        'procobj-meshes.bin' = 'MAPX_PROCOBJ_TRACE'
        'procobj-hits.bin'   = 'MAPX_PROCOBJ_TRACE'
        'procobj-scales.bin' = 'MAPX_PROCOBJ_TRACE'
        'procobj-origins.bin' = 'MAPX_PROCOBJ_TRACE'
        # `-bary` was written by the probe but never listed here, so the audit could not have caught
        # its absence — the same shape as the corpus gap that made `decompose` silently not run.
        'procobj-bary.bin'   = 'MAPX_PROCOBJ_TRACE'
        'procobj-transforms.bin' = 'MAPX_PROCOBJ_TRACE'
        'stages.jsonl'       = 'always — and the only source of the real per-stage order'
        'stages.json'        = 'always — its absence means worldgen never ran'
    }
    if ($ProcObjWater) {
        $profileVars['MAPX_PROCOBJ_WATER'] = '1'
        foreach ($part in 'meshes', 'hits', 'origins', 'bary', 'transforms') {
            $artefacts["procobj-water-$part.bin"] = 'MAPX_PROCOBJ_WATER'
        }
    }
} elseif ($MonumentSurvey) {
    # Runs to completion: the monument stages span orders 11 to 147, so there is no early stop that
    # still sees the late folders (cave, underwater_lab, offshore, lighthouse).
    $profileVars = @{ MAPX_MONUMENT_DUMP = '1' }
    $artefacts = [ordered]@{
        'monuments.json' = 'MAPX_MONUMENT_DUMP'
        'stages.json'    = 'always — its absence means worldgen never ran'
    }
} elseif ($AssetRules) {
    # Runs to completion: a folder is only dumped once some stage loads it, and the object placers
    # run as late as order 165. MAPX_ASSET_RULES='*' takes every prefab; a comma-separated substring
    # list narrows it. MAPX_MONUMENT_DUMP is not set — the sweep hooks the Prefab constructor, so
    # monument prefabs arrive through it too, without monuments.json's 1 GB back-reference bloat.
    $profileVars = @{ MAPX_ASSET_RULES = '*' }
    $artefacts = [ordered]@{
        'assetrules.json' = 'MAPX_ASSET_RULES'
        'prefabs.json'    = 'always — the placement oracle this tier is scored against'
        'stages.jsonl'    = 'always — its absence means worldgen never ran'
    }
} elseif ($Placers) {
    # No MAPX_SNAPSHOT: every map these stages read is already captured per stage boundary by an
    # -AllStages run, and re-capturing costs 0.85 GB at size 1000 to add nothing.
    $profileVars = @{
        MAPX_DECOR_DUMP       = '1'
        MAPX_PLACER_COUNTERS  = '1'
    }
    $artefacts = [ordered]@{
        'decor.json'            = 'MAPX_DECOR_DUMP'
        'placer-counters.json'  = 'MAPX_PLACER_COUNTERS'
        'prefabs.json'          = 'always — the placed decor, which is what a port is scored against'
        'stages.json'           = 'always — its absence means worldgen never ran'
    }
} elseif ($monument) {
    $stopOrder = ($orders | Measure-Object -Maximum).Maximum
    $profileVars = @{
        # Every monument stage under study needs its own input snapshot — the terrain maps are
        # identical across a run of consecutive PlaceMonuments stages, but landmarks.json is not:
        # Path.Monuments accumulates, and it is what GetDistanceInfo scores against.
        MAPX_SNAPSHOT         = (($orders | ForEach-Object { "PlaceMonuments@$_" }) -join ',')
        MAPX_MONUMENT_DUMP    = '1'
        MAPX_MONUMENT_FOLDER  = ($folders -join ',')
        MAPX_MONUMENT_TRACE   = "$MonumentLimit"
        MAPX_MONUMENT_SCORE   = "$MonumentLimit"
    }
    # CheckEnvironmentVolumes(Underground|TrainTunnels) is a monument accept gate, and monuments.json
    # does not dump environmentVolumes — so without this the port over-accepts and `replay` says so
    # per candidate. It is decisive for the monuments that live underground: Caves @99 scored
    # 3,475 / 111,692 with every OTHER modelled gate passing wide and 62 candidates reaching this one.
    #
    # OPT-IN, unlike the placer profiles that set it unconditionally, because the checks half is
    # expensive at 4500: EnvironmentManager.Check is postfixed on every call and the dump reached
    # 181 MB, which exhausted memory mid-run and lost the orders after it. Ask for it on the capture
    # that needs it, and expect that run to hold fewer orders.
    if ($EnvVolumes) { $profileVars['MAPX_ENV_VOLUME_DUMP'] = '1' }
    $artefacts = [ordered]@{
        'snapshots'     = 'MAPX_SNAPSHOT'
        'monuments.json' = 'MAPX_MONUMENT_DUMP'
        'terrain.json'  = 'MAPX_SNAPSHOT'
        'stages.jsonl'  = 'always — its absence means worldgen never ran'
    }
    if ($EnvVolumes) {
        $artefacts['env_volumes.json']       = 'MAPX_ENV_VOLUME_DUMP'
        $artefacts['env_volume_checks.json'] = 'MAPX_ENV_VOLUME_DUMP'
    }
    foreach ($order in $orders) {
        $artefacts["monument-draws-{0:D3}.bin" -f $order] = 'MAPX_MONUMENT_TRACE + MAPX_MONUMENT_FOLDER'
        $artefacts["monument-scores-{0:D3}.bin" -f $order] = 'MAPX_MONUMENT_SCORE + MAPX_MONUMENT_FOLDER'
        $artefacts["snapshots/{0:D3}-PlaceMonuments-in/landmarks.json" -f $order] = 'MAPX_SNAPSHOT'
    }
} elseif ($AllStages) {
    # Every ProceduralComponent boundary, so each stage can be ported and scored in isolation
    # against the state the game actually had. MAPX_SNAPSHOT='*' covers stages only — the
    # MonumentNode and ProceduralObject tiers are excluded in Snapshots.Dump, without which the
    # unseeded tier's 6,080 calls at size 4500 would write ~1.3 TB.
    #
    # FULL is not optional here: the cliff and decor placers read alpha and water, so a capture
    # without them cannot validate 43% of the 4500 run.
    #
    # DEDUP writes a stage's input as a pointer to the previous stage's output, which it is
    # byte-identical to — only ShouldRun runs between them and it writes no map. 1.56 GB -> 0.85 GB
    # at size 1000, 24.9 GB -> 12.5 GB at 4500; verify::snapshot_dir follows the pointer.
    #
    # Without MONUMENT_DUMP a whole-pipeline capture has no monuments.json at all, and every stage
    # that reads prefab bounds or pathConnects has to be pointed at an older trace with
    # MAPX_MONUMENTS.
    #
    # MONUMENT_RULES=0 is not optional at this scale. With the rules on, monuments.json is 1 GB and
    # is rewritten after each of the twelve monument stages — 12 GB of writes and roughly 15s added
    # per stage. The rules are static prefab data that -MonumentSurvey captures once; what this
    # profile needs from the dump is the ids, bounds, priorities and pathConnects, which are free.
    #
    # DUNGEON_DUMP belongs here and only here: the two dungeon stages write no map of their own, so
    # a snapshot pair around them scores almost nothing (321 topology cells at size 1000, from the
    # spawned prefabs' TerrainModifiers). The dump is what makes them scorable — the four autospawn
    # folders' socket/volume data, and segmentsTotal, which is strictly richer than prefabs.json.
    # It is cheap: ~60 prefabs and ~60 segments, written twice per run.
    #
    # ENV_VOLUME_DUMP belongs here for the same reason and is the other half of it. Three stages —
    # GenerateDungeonGrid @49, PlaceCliffs @109 and PlaceDecorUniform "Cliffs Jutting" @117 — gate on
    # EnvironmentManager.Check against the live scene, and the volume set it queries is exactly the
    # colliders of prefabs spawned at earlier orders. Nothing in a snapshot pair records those, so
    # all three read as blocked-on-scene-state without it. Delta-encoded and written per stage, so
    # the cost is the volumes themselves and not a copy of them per boundary.
    $profileVars = @{
        MAPX_SNAPSHOT         = '*'
        MAPX_SNAPSHOT_FULL    = '1'
        MAPX_SNAPSHOT_DEDUP   = '1'
        MAPX_MONUMENT_DUMP    = '1'
        MAPX_MONUMENT_RULES   = '0'
        MAPX_DUNGEON_DUMP     = '1'
        MAPX_ENV_VOLUME_DUMP  = '1'
    }
    $artefacts = [ordered]@{
        'snapshots'                = 'MAPX_SNAPSHOT'
        'terrain.json'             = 'MAPX_SNAPSHOT'
        'monuments.json'           = 'MAPX_MONUMENT_DUMP'
        'dungeonrules.json'        = 'MAPX_DUNGEON_DUMP'
        'dungeon.json'             = 'MAPX_DUNGEON_DUMP'
        'env_volumes.json'         = 'MAPX_ENV_VOLUME_DUMP'
        'env_volume_checks.json'   = 'MAPX_ENV_VOLUME_DUMP'
        'statics.json'             = 'always — the class-level constants every placement stage needs'
        'stages.jsonl'             = 'always — and the only source of the real per-stage order'
        'number-format.json'       = 'always — the negative-zero self-test payload'
    }
} elseif ($MapOnly) {
    $profileVars = @{}
    $artefacts = [ordered]@{
        'stages.jsonl'       = 'always — the schedule for a new size'
        'stages.json'        = 'always — its absence means worldgen never ran'
        'proceduralmap.*.map' = 'the game .map, moved out of the server identity'
    }
} else {
    $profileVars = @{
        MAPX_SNAPSHOT       = 'GenerateHeight,GenerateBiome,GenerateTopology,GenerateSplat,GenerateErosion,GenerateRiverLayout'
        MAPX_EROSION_TRACE  = $ErosionTrace
        MAPX_NORMAL_TRACE   = "$SampleCount"
        MAPX_HEIGHT_TRACE   = "$SampleCount"
    }
    # artefact -> the variable that produces it, for the audit.
    $artefacts = [ordered]@{
        'snapshots'              = 'MAPX_SNAPSHOT'
        'erosion/iterations.txt' = 'MAPX_EROSION_TRACE'
        'normals.bin'            = 'MAPX_NORMAL_TRACE'
        'heights.bin'            = 'MAPX_HEIGHT_TRACE'
        'paths.json'             = 'MAPX_SNAPSHOT (GenerateRiverLayout)'
        'terrain.json'           = 'MAPX_SNAPSHOT'
        'stages.json'            = 'always — its absence means worldgen never ran'
    }
}

# Orthogonal to the profile chain — see the parameter comment. Added after it so it composes with
# whichever branch ran, and audited like any other artefact so a run that asked for the matrices and
# produced none says so.
if ($PlacementMatrix) {
    $profileVars.MAPX_PLACEMENT_MATRIX = $PlacementMatrix
    $artefacts['placement-matrices.json'] = 'MAPX_PLACEMENT_MATRIX'
}
if ($RoadsideTrace -gt 0) {
    $profileVars.MAPX_ROADSIDE_TRACE = "$RoadsideTrace"
    $artefacts['roadside-*.json'] = 'MAPX_ROADSIDE_TRACE'
}
if ($SpawnRotation) {
    $profileVars.MAPX_SPAWN_ROTATION = '1'
    $artefacts['spawn-rotations.bin'] = 'MAPX_SPAWN_ROTATION'
}
if ($CostmapTrace) {
    $profileVars.MAPX_COSTMAP_TRACE = '1'
    $artefacts['costmap-*.bin'] = 'MAPX_COSTMAP_TRACE'
}
if ($WorldConfig) {
    $WorldConfig = (Resolve-Path $WorldConfig).Path
    $artefacts['worldconfig.json'] = '-WorldConfig'
}
if ($Overrides) {
    $Overrides = (Resolve-Path $Overrides).Path
    $profileVars.MAPX_OVERRIDES = $Overrides
    $artefacts['overrides-applied.json'] = 'MAPX_OVERRIDES'
}

# Set for every profile, and torn down with them in the finally. The probe picks the staging
# directory, so this is the half of the -Name isolation that lives on the probe's side.
$profileVars.MAPX_RUN_NAME = $identity

Write-Host "seed $Seed  size $Size  identity $identity" -ForegroundColor Cyan
Write-Host "  server   $ServerDir"
Write-Host "  trace    traces/$Name"
$profileVars.GetEnumerator() | ForEach-Object { Write-Host "  $($_.Key) = $($_.Value)" -ForegroundColor DarkGray }

if ($DryRun) { Write-Host "`ndry run — nothing launched" -ForegroundColor Yellow; exit 0 }

Write-Host "`nbuilding and deploying probe..." -ForegroundColor DarkGray
Push-Location $repo
# The Taskfile resolves the server from RUST_SERVER_DIR, else port-build.env: without this the probe
# compiles against, and deploys to, the pinned build rather than -ServerDir.
$env:RUST_SERVER_DIR = $ServerDir
try { $build = task probe:deploy 2>&1 | Out-String } finally { Pop-Location }
# The exit code is load-bearing and easy to lose: this shell runs with
# $PSNativeCommandUseErrorActionPreference off, so a failed `task` does NOT throw despite
# $ErrorActionPreference = 'Stop'. Swallowing it leaves the PREVIOUS DLL deployed and the run
# produces a complete, plausible trace of the code you just edited away from.
if ($LASTEXITCODE -ne 0) {
    Write-Host $build
    Write-Error "probe build/deploy failed — refusing to capture with a stale DLL"
    exit 1
}
$deployed = Get-ChildItem $harmony -Filter 'MapExplorer.WorldProbe.dll' -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $deployed) { Write-Error "probe:deploy reported success but no probe DLL in $harmony"; exit 1 }
Write-Host ("  probe dll {0:yyyy-MM-dd HH:mm:ss}" -f $deployed.LastWriteTime) -ForegroundColor DarkGray

# Talos mods add boot noise and dial a dead socket; moved aside for the run, restored in `finally`.
$parked = @()
Get-ChildItem $harmony -Filter 'Talos.*.dll' -ErrorAction SilentlyContinue | ForEach-Object {
    $to = "$($_.FullName).parked"
    Move-Item $_.FullName $to -Force
    $parked += @{ From = $to; To = $_.FullName }
}

if (Test-Path $runDir) { Remove-Item $runDir -Recurse -Force }

$server = $null
try {
    foreach ($entry in $profileVars.GetEnumerator()) {
        Set-Item -Path "Env:$($entry.Key)" -Value $entry.Value
    }

    # -ArgumentList joins an array on spaces without quoting, so a value containing a space becomes
    # two arguments: '+server.level','Procedural Map' arrives as `+server.level Procedural Map` and
    # the level silently becomes "Procedural". That cost a capture — WorldSetup never ran and the
    # trace came out with no stage prefix at all. Quoted here rather than omitted, so the intent
    # survives someone changing the default.
    $arguments = @(
        '-batchmode', '-nographics', '-logfile', "`"$log`"",
        '+server.identity', $identity,
        '+server.seed', "$Seed",
        '+server.worldsize', "$Size",
        '+server.level', '"Procedural Map"',
        # Build 26139947 defaults both ON and uploads every generated .map/map image to Facepunch.
        '+server.autouploadmap', 'false',
        '+server.autouploadmapimages', 'false'
    )
    if ($WorldConfig) {
        # Resolved against server.rootFolder (server/<identity>). A file, not +world.configstring:
        # -ArgumentList does not quote JSON.
        $identityDir = Join-Path $ServerDir "server/$identity"
        New-Item -ItemType Directory -Force $identityDir | Out-Null
        Copy-Item $WorldConfig (Join-Path $identityDir 'mapx-worldconfig.json') -Force
        $arguments += '+world.configfile', 'mapx-worldconfig.json'
    }

    Write-Host "generating (log: $log)..." -ForegroundColor DarkGray
    $server = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory $ServerDir -PassThru

    $deadline = (Get-Date).AddMinutes($TimeoutMinutes)
    if ($GjkInput -or $oracle) {
        # The designed oracles run from the first StagePrefix, so the answers land long before any
        # terrain is generated and there is nothing to wait for afterwards.
        $out = Join-Path $runDir $(if ($GjkInput) { 'gjk-out.bin' } else { "$($oracle.Stem)-out.bin" })
        while (-not (Test-Path $out)) {
            if ($server.HasExited) { Write-Error "server exited (code $($server.ExitCode)) before answering — see $log"; exit 1 }
            if ((Get-Date) -gt $deadline) { Write-Error "timed out after $TimeoutMinutes min — see $log"; exit 1 }
            Start-Sleep -Seconds 2
        }
        Write-Host "  oracle answered" -ForegroundColor DarkGray
    } elseif ($monument -or $StopAfterOrder -gt 0) {
        # Wait for the stage RECORD, not for the snapshot directory. StagePrefix writes the "-in"
        # snapshot but StagePostfix flushes the draw and score streams, so a wait on the directory
        # returns a full stage early and the trace ends mid-capture. The record is written last.
        $stages = Join-Path $runDir 'stages.jsonl'
        $reached = $false
        $maxSeen = -1
        while (-not $reached) {
            if ($server.HasExited) { Write-Error "server exited (code $($server.ExitCode)) before order $stopOrder (highest seen: $maxSeen) — see $log"; exit 1 }
            if ((Get-Date) -gt $deadline) { Write-Error "timed out after $TimeoutMinutes min waiting for order $stopOrder (highest seen: $maxSeen) — a build that renumbers stages can skip it entirely; see $log"; exit 1 }
            if (Test-Path $stages) {
                # At-or-past, not equality: build 25129933 renumbered every stage past 100, so an
                # `==` wait for an order the build never emits idles until -TimeoutMinutes.
                foreach ($line in Get-Content $stages -ErrorAction SilentlyContinue) {
                    if ($line -notmatch '"kind"\s*:\s*"stage"') { continue }
                    if ($line -match '"order"\s*:\s*(\d+)' -and [int]$Matches[1] -gt $maxSeen) { $maxSeen = [int]$Matches[1] }
                }
                $reached = $maxSeen -ge $stopOrder
            }
            if (-not $reached) { Start-Sleep -Seconds 5 }
        }
        Write-Host "  reached order $maxSeen (wanted >= $stopOrder); settling ${SettleSeconds}s before stopping" -ForegroundColor DarkGray
        Start-Sleep -Seconds $SettleSeconds
    } else {
        # stages.json is written by Trace.Finish at WorldSerialization.Save — generation is done.
        $done = Join-Path $runDir 'stages.json'
        while (-not (Test-Path $done)) {
            if ($server.HasExited) { Write-Error "server exited (code $($server.ExitCode)) before writing stages.json — see $log"; exit 1 }
            if ((Get-Date) -gt $deadline) { Write-Error "timed out after $TimeoutMinutes min — see $log"; exit 1 }
            Start-Sleep -Seconds 5
        }
        Write-Host "  generation complete" -ForegroundColor DarkGray

        # Trace.Finish fires at the START of WorldSerialization.Save, so stages.json appears while
        # the .map is still being written. Killing here truncates it — at size 1000 the file lands
        # inside the 5s poll granularity and survives, which is why every 1000 map in the corpus
        # parses and every 4500 one captured this way is truncated at a different length. Wait for
        # the size to hold steady instead.
        $map = Join-Path $ServerDir "server/$identity/proceduralmap.$Size.$Seed.*.map"
        $last = -1; $stable = 0
        while ($stable -lt 3) {
            if ($server.HasExited) { break }
            if ((Get-Date) -gt $deadline) { Write-Warning "map still growing at timeout — it will be truncated"; break }
            $f = Get-Item $map -ErrorAction SilentlyContinue | Select-Object -First 1
            $size = if ($f) { $f.Length } else { -1 }
            if ($size -ge 0 -and $size -eq $last) { $stable++ } else { $stable = 0 }
            $last = $size
            Start-Sleep -Seconds 3
        }
        if ($last -gt 0) { Write-Host "  map settled at $last bytes" -ForegroundColor DarkGray }
    }
}
finally {
    # Only ever the process this script started.
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    # Stop-Process returns before the handles close; the collect below needs them closed.
    if ($server) { $server.WaitForExit(60000) | Out-Null }
    foreach ($entry in $profileVars.Keys) { Remove-Item "Env:$entry" -ErrorAction SilentlyContinue }
    foreach ($p in $parked) { Move-Item $p.From $p.To -Force -ErrorAction SilentlyContinue }
}

$destination = Join-Path $repo "traces/$Name"
# Cleared, not merged into. Re-capturing 4500-1337-ue with orders 13,15 would otherwise leave the
# previous run's monument-draws-017.bin in place, where the audit below reports it present and
# verify.ps1 discovers order 17 from it — a stage scored against a trace no longer in the corpus.
if (Test-Path $destination) { Remove-Item $destination -Recurse -Force }
New-Item -ItemType Directory -Force $destination | Out-Null
# Moved, not copied. A 4500 -AllStages run stages ~14 GB, and copying needs that much again while
# both trees exist — which is what filled the disk mid-collect. $runDir is not read after this.
Move-Item "$runDir/*" $destination -Force
Remove-Item $runDir -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "collected into traces/$Name" -ForegroundColor DarkGray
# A custom capture's .map is its end-to-end oracle (scripts/verify/customcheck.sh).
if ($MapOnly -or $WorldConfig -or $Overrides) {
    $identityDir = Join-Path $ServerDir "server/$identity"
    # Stop-Process returns before the handles close; the map is still locked until it exits.
    if ($server) { $server.WaitForExit(60000) | Out-Null }
    # Not keyed on $Size: the map-settle loop above reuses `$size`, and PowerShell names are case-blind.
    Get-ChildItem $identityDir -Filter 'proceduralmap.*.map' -ErrorAction SilentlyContinue |
        Move-Item -Destination $destination -Force
    if (Get-ChildItem $destination -Filter 'proceduralmap.*.map') {
        Remove-Item $identityDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# The questions are not committed — verify.ps1 regenerates them from designed_pairs() — so nothing
# otherwise ties these answers to the boxes that produced them. Editing the generator then scores
# the port against answers to different boxes, which reads as a porting regression. Cost a session
# once: the single-precision EulerToQuaternion fix silently invalidated the rotated, monument and
# witness groups.
if ($GjkInput) {
    (Get-FileHash $GjkInput -Algorithm SHA256).Hash |
        Set-Content (Join-Path $destination 'gjk-in.sha256') -NoNewline
}
if ($oracle) { Copy-Item $oracle.In (Join-Path $destination "$($oracle.Stem)-in.bin") -Force }
if ($WorldConfig) { Copy-Item $WorldConfig (Join-Path $destination 'worldconfig.json') -Force }

Write-Host "`ncaptured:" -ForegroundColor Cyan
$missing = 0
foreach ($entry in $artefacts.GetEnumerator()) {
    $present = Test-Path (Join-Path $destination $entry.Key)
    if ($present) {
        Write-Host ("  {0,-24} yes" -f $entry.Key) -ForegroundColor Green
    } else {
        $missing++
        Write-Host ("  {0,-24} MISSING — {1}" -f $entry.Key, $entry.Value) -ForegroundColor Red
    }
}

# A stream that lands exactly on its cap is truncated, and truncation is invisible downstream: the
# replay reports "200000 / 200000 EXACT" for what is only a prefix of the stage. Draws are 12 bytes,
# score records 72.
foreach ($order in $orders) {
    foreach ($stream in @(@{ stem = 'monument-draws'; width = 12 }, @{ stem = 'monument-scores'; width = 72 })) {
        $file = Join-Path $destination ("{0}-{1:D3}.bin" -f $stream.stem, $order)
        if (-not (Test-Path $file)) { continue }
        $records = (Get-Item $file).Length / $stream.width
        if ($records -ge $MonumentLimit) {
            Write-Host ("  {0,-24} CAPPED at {1:N0} records — re-run with a higher -MonumentLimit" -f (Split-Path $file -Leaf), $records) -ForegroundColor Yellow
        }
    }
}

# -Full's whole point is that ONE trace answers every PlaceMonuments instance and every placer, so
# the audit is per instance rather than per file name. A structurally complete trace with the draw
# stream silently absent for eight of the eighteen instances is exactly the failure this profile
# exists to end, and it is invisible in the artefact list above — snapshots/ is "yes" either way.
if ($Full) {
    Write-Host "`nper-instance:" -ForegroundColor Cyan
    $stagesJsonl = Join-Path $destination 'stages.jsonl'
    if (-not (Test-Path $stagesJsonl)) {
        Write-Host "  no stages.jsonl — worldgen never ran; nothing below can be checked" -ForegroundColor Red
        $missing++
    } else {
        $instances = @()
        foreach ($line in Get-Content $stagesJsonl) {
            if ($line -notmatch '"kind"\s*:\s*"stage"') { continue }
            if ($line -notmatch '"type"\s*:\s*"(?:[\w.]*\.)?(PlaceMonuments)"') { continue }
            $order = if ($line -match '"order"\s*:\s*(\d+)') { [int]$Matches[1] } else { -1 }
            $desc = if ($line -match '"Description"\s*:\s*"([^"]*)"') { $Matches[1] } else { '' }
            $folder = if ($line -match '"ResourceFolder"\s*:\s*"([^"]*)"') { $Matches[1] } else { '' }
            $instances += [pscustomobject]@{ Order = $order; Description = $desc; Folder = $folder }
        }
        Write-Host ("  {0} PlaceMonuments instance(s) in stages.jsonl" -f $instances.Count)

        # placer-counters.json is read once and indexed by order: `folder_window` in the port sums
        # addPrefab over earlier orders sharing a folder to get the offset, and over the stage's own
        # order to bound the length, so a row missing for ANY placer order breaks every later
        # stage's slice, not just its own. A missing row is an error there, never a default.
        $countersPath = Join-Path $destination 'placer-counters.json'
        $counterOrders = @()
        if (Test-Path $countersPath) {
            $counterOrders = ([regex]::Matches((Get-Content $countersPath -Raw), '"order"\s*:\s*(\d+)') |
                ForEach-Object { [int]$_.Groups[1].Value })
        }
        Write-Host ("  {0} placer-counters.json row(s)" -f $counterOrders.Count)
        $scoreUnbound = [bool](Select-String -Path $log -Pattern 'monument score: (anchors not found|.*not patched)' -ErrorAction SilentlyContinue)

        foreach ($instance in $instances | Sort-Object Order) {
            $draws = Join-Path $destination ("monument-draws-{0:D3}.bin" -f $instance.Order)
            $scores = Join-Path $destination ("monument-scores-{0:D3}.bin" -f $instance.Order)
            $label = "{0,3} {1,-20}" -f $instance.Order, $instance.Description
            if (-not (Test-Path $draws)) {
                $missing++
                Write-Host ("  $label MISSING monument-draws — {0} was not matched by MAPX_MONUMENT_FOLDER" -f $instance.Folder) -ForegroundColor Red
                continue
            }
            $d = (Get-Item $draws).Length / 12
            $s = if (Test-Path $scores) { (Get-Item $scores).Length / 72 } else { -1 }
            # Zero draws is legal — Mountains @11 places nothing at size 4500 — but it is never what
            # a capture wanted, and it reads identically to a patch that never fired.
            if ($d -eq 0) {
                Write-Host ("  $label EMPTY draw stream — the stage drew nothing, or MonumentTrace never fired") -ForegroundColor Yellow
            } elseif ($d -ge $MonumentLimit) {
                Write-Host ("  $label CAPPED at {0:N0} draws — re-run with a higher -MonumentLimit" -f $d) -ForegroundColor Yellow
            } else {
                Write-Host ("  $label {0,10:N0} draws {1,10:N0} scores" -f $d, $s) -ForegroundColor Green
            }
            # Zero records is legal when no candidate reaches the tier check and passes the distance
            # gate (placer-counters' checkTierPlacement / tryGetDistanceScore say how many tried); it
            # is only a probe failure when the transpiler said so.
            if ($s -eq 0 -and $scoreUnbound) {
                $missing++
                Write-Host ("  $label EMPTY score stream — MonumentScoreTrace's anchors did not bind; see the server log for 'monument score:'") -ForegroundColor Red
            } elseif ($s -eq 0 -and $d -gt 0) {
                Write-Host ("  $label no score records — no candidate passed tier + distance gates (legal; see placer-counters)") -ForegroundColor DarkGray
            }
        }

        # The rules are the other half of what -Placers and -MonumentSurvey held apart. A dump with
        # every rule array null is structurally complete and scores nothing — the port prints
        # "no rule data for <folder>" and returns 0, which reads as a pass in a summary.
        # `null` is what MonumentDump writes for a folder outside MAPX_MONUMENT_FOLDER, and once
        # parsed it is indistinguishable from "this prefab genuinely has no rules" — see
        # prefab/monument.rs's rules_captured. Streamed, not Get-Content -Raw: ~1 GB with rules on.
        $monumentsPath = Join-Path $destination 'monuments.json'
        if (Test-Path $monumentsPath) {
            $mb = (Get-Item $monumentsPath).Length / 1MB
            # -SimpleMatch: no regex escape — a `\[` here matched nothing and reported every capture as rule-less.
            $captured = @(Select-String -Path $monumentsPath -Pattern '"terrainAnchors": [' -SimpleMatch).Count
            $uncaptured = @(Select-String -Path $monumentsPath -Pattern '"terrainAnchors": null' -SimpleMatch).Count
            if ($captured -eq 0) {
                $missing++
                Write-Host ("  monuments.json {0:N0} MB but NOT ONE prefab has rules — MAPX_MONUMENT_RULES did not take" -f $mb) -ForegroundColor Red
            } elseif ($uncaptured -gt 0) {
                Write-Host ("  monuments.json {0:N0} MB, {1} prefab(s) with rules, {2} with rules NULL — those folders were not in MAPX_MONUMENT_FOLDER" -f $mb, $captured, $uncaptured) -ForegroundColor Yellow
            } else {
                Write-Host ("  monuments.json {0:N0} MB, {1} prefab(s) with rules" -f $mb, $captured) -ForegroundColor Green
            }
        }
    }
}

$uploads = @(Select-String -Path $log -Pattern 'uploaded to backend' -SimpleMatch -ErrorAction SilentlyContinue)
if ($uploads) {
    $missing++
    $uploads | ForEach-Object { Write-Host "  UPLOADED: $($_.Line)" -ForegroundColor Red }
}

if ($WorldConfig -or $Overrides) {
    & "$PSScriptRoot/custom-audit.ps1" -Trace $destination -WorldConfig $WorldConfig -Overrides $Overrides
    $missing += $LASTEXITCODE
}

$size = (Get-ChildItem $destination -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
Write-Host ("`n{0:N0} MB in traces/{1}, {2} artefact(s) missing" -f $size, $Name, $missing)

if ($Verify) {
    Write-Host ''
    & "$PSScriptRoot/../verify/verify.ps1" -Trace $destination -Seed $Seed -Size $Size
    # Both counts, not just verify's: a capture missing three artefacts and failing no stage is a
    # thin trace reading as a green sweep, which is the failure this script exists to prevent.
    exit ($LASTEXITCODE + $missing)
}
exit $missing
