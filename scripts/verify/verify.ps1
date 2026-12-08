<#
.SYNOPSIS
Runs every implemented stage against a trace and prints a per-stage blame table.

.DESCRIPTION
The lockstep tool: after a game update, regenerate a trace with `task probe:collect` and run this to
see which stages still match. Each stage runs as its own process so that a stage which aborts on a
missing prerequisite cannot take the rest of the run with it.

Exit code is the number of failing stages. Skipped stages do not count as failures — a stage whose
inputs are absent has not been tested, which is different from a stage that is wrong.

A run that reports a handful of failures immediately after a build, with clean runs either side, is
a RELINK RACE and not an intermittent. A stage from a previous sweep can outlive it and keep the
executable open; the next `cargo build` then either fails outright with
"failed to remove file worldgen-lab.exe — Access is denied" or, worse, wins the race and launches later
stages against a half-written binary. Diagnosed from `Get-Process worldgen-lab` showing an orphaned
stage process still holding the file.

The fix is to make sure a sweep's processes have exited before the next build — NOT to re-run until
it looks green. If it happens, capture the failing row names first: that is the only thing that
distinguishes this from a real intermittent, and a green re-run proves nothing on its own.
#>
param(
    [string]$Trace,
    [int]$Seed = 12345,
    [int]$Size = 1000,
    [string]$Dll,
    # Cargo profile to build and run: `release` for anything timed, `fast` for correctness (same floats).
    [ValidateSet('release', 'fast')]
    [string]$CargoProfile = 'release',
    [switch]$VerboseOutput
)

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../paths.ps1"
if (-not $Dll) { $Dll = "$RustServerDir/RustDedicated_Data/Plugins/x86_64/RustNative.dll" }

# -Seed and -Size default independently of -Trace, so `verify.ps1 -Trace traces/<build>-4500-1337` alone
# would run the whole table at 12345/1000 and report failures that look like porting bugs. The
# defaults belong to the default trace only.
if ($PSBoundParameters.ContainsKey('Trace') -and -not ($PSBoundParameters.ContainsKey('Seed') -and $PSBoundParameters.ContainsKey('Size'))) {
    Write-Error "-Trace given without -Seed and -Size: a trace does not carry them, and the defaults belong to traces/$PortBuild-1000-12345"
    exit 1
}
if (-not $Trace) { $Trace = "$PSScriptRoot/../../traces/$PortBuild-1000-12345" }
if (-not (Test-Path $Trace)) {
    Write-Error "no trace at $Trace — capture it first (docs/guides/PROBE-RUNBOOK.md)"
    exit 1
}

$worldgen = Join-Path $PSScriptRoot '../../worldgen'
$exe = Join-Path $worldgen "target/$CargoProfile/worldgen-lab.exe"
$Trace = (Resolve-Path $Trace).Path
$snapshots = Join-Path $Trace 'snapshots'

Write-Host "building ($CargoProfile)..." -ForegroundColor DarkGray
Push-Location $worldgen
try { $build = cargo build --profile $CargoProfile 2>&1 | Out-String } finally { Pop-Location }
if ($LASTEXITCODE -ne 0 -or -not (Test-Path $exe)) {
    Write-Host $build
    Write-Error "build failed"
    exit 1
}
if ($VerboseOutput) { Write-Host $build -ForegroundColor DarkGray }

$results = [System.Collections.ArrayList]::new()

# $PortProtocol (port-build.env, via paths.ps1) is compared with the number in `mapFileName`: a
# protocol, not a steam buildid.

# The build a trace came from, so a fixture the game has since moved past cannot be read as a
# porting bug. `world.json` records it in `mapFileName` (proceduralmap.<size>.<seed>.<build>.map).
$traceBuild = $null
$worldJson = Join-Path $Trace 'world.json'
if (Test-Path $worldJson) {
    $mapName = (Get-Content $worldJson -Raw | ConvertFrom-Json).mapFileName
    if ($mapName -match '\.(\d+)\.map$') { $traceBuild = [int]$Matches[1] }
}
$staleBuild = $traceBuild -and $traceBuild -ne $PortProtocol

# A failure against a trace from another build is reported, not counted. The port cannot match two
# games at once, and a red row here means "this changed since build N" — which is information worth
# printing and not a defect to fix. A PASS still counts: it says the stage did not change.
# DEGRADED is the same bargain one level down: `runtime/degraded.rs` prints a note when the port took a worse
# path because *this* trace lacked a field, so a miss is a statement about the capture and not about
# the port. Graded before $staleBuild because it is the more specific answer.
#
# It can mask a real miss — a genuine bug on a degraded trace also grades DEGRADED. That is why the
# row prints the missing field: a DEGRADED row is an instruction to re-score against a trace that
# carries it, not a pass. The `verify:all` rows are chosen so that, between them, the traces carry
# $worldPosition, placement-matrices.json, procobj-alpha.bin and a same-run pair of dungeon dumps.
#
# This only works if the stage reaches the note. Two holes were found on 2026-09-08: a site that
# used println! instead of degraded::note, and cli/stage.rs reporting on the Ok arm only, which
# dropped the note from every stage that refuses BECAUSE the capture is short. See runtime/degraded.rs.
$degradedNote = 'note: this trace has no (\S+) \(([^)]*)\)'

function Grade {
    param([int]$Code, [bool]$Degraded)
    if ($Code -eq 0) { return 'PASS' }
    if ($Degraded) { return 'DEGRADED' }
    if ($staleBuild) { return 'STALE' }
    'FAIL'
}

# The detail filter keeps only lines that look like a result, which silently dropped every line of a
# *miss* that was not phrased as "differ" — `GenerateRailLayout@51` showed a bare "FAIL placement
# EXACT" with the four mismatching nodes and the degraded note both filtered out. Prefixing the
# missing field means the row says what to fix rather than only that something is wrong.
function Add-DegradedDetail {
    param([string]$Output, [string]$Detail)
    $m = [regex]::Match($Output, $degradedNote)
    if (-not $m.Success) { return $Detail }
    "needs $($m.Groups[1].Value) from $($m.Groups[2].Value) — $Detail"
}

# A command that exits clean while reporting it had nothing to test is a SKIP, not a PASS — same
# rule as a missing snapshot. A monument replay without the score stream checks only the draw stream,
# leaving the gates, distances and rotations untested; UNSCORED and VACUOUS come from cli/stage.rs
# and mean the claim was scored against no truth, or against truth identical to the input.
#
# Both row-building paths must consult this — the hand-written checks below AND the discovered
# per-boundary loop at the end. It lived inside Invoke-Stage until 2026-09-02, so every `@order` row
# ignored it and VACUOUS rows printed the marker in the Detail column while still reading PASS.
$nothingTested = @{
    'no rule data'  = 'trace has no captured prefab rules'
    'no score data' = 'trace has no monument-scores — draws only, gates untested'
    'UNSCORED'      = 'claimed an output the capture holds no truth for'
    'VACUOUS'       = 'every claimed output is byte-identical in the capture — an identity port would pass'
    'UNTESTABLE'    = 'the trace lacks an input this stage needs — see the stage output for which'
}

function Untested-Reason {
    param([string]$Output, [int]$Code)
    if ($Code -ne 0) { return $null }
    foreach ($marker in $nothingTested.GetEnumerator()) {
        if ($Output -cmatch $marker.Key) { return $marker.Value }
    }
    $null
}

# `$Args` would collide with PowerShell's automatic variable and silently splat the wrong list.
function Invoke-Stage {
    param([string]$Name, [string[]]$StageArgs, [string]$SkipReason)

    if ($SkipReason) {
        [void]$results.Add([pscustomobject]@{ Stage = $Name; Result = 'SKIP'; Detail = $SkipReason })
        return
    }

    $output = & $exe @StageArgs 2>&1 | Out-String
    $code = $LASTEXITCODE
    if ($VerboseOutput) { Write-Host $output -ForegroundColor DarkGray }

    # Each command prints one result line per layer it checked and exits non-zero on any mismatch,
    # so the exit code decides pass/fail and the output supplies the detail. Case-sensitive: the
    # usage text contains the word "exact" in prose.
    $detail = ($output -split "`n" | Where-Object { $_ -cmatch 'EXACT|differ|LENGTH|no snapshot|diverge|y want|\|d\||\(\s*\d+\.\d\d\d%\)' } |
        ForEach-Object { $_.Trim() }) -join '; '
    if (-not $detail) { $detail = (($output -split "`n" | Where-Object { $_.Trim() }) | Select-Object -Last 1).Trim() }

    $reason = Untested-Reason -Output $output -Code $code
    if ($reason) {
        [void]$results.Add([pscustomobject]@{ Stage = $Name; Result = 'SKIP'; Detail = $reason })
        return
    }

    $degraded = $output -cmatch $degradedNote
    if ($degraded -and $code -ne 0) { $detail = Add-DegradedDetail -Output $output -Detail $detail }
    [void]$results.Add([pscustomobject]@{ Stage = $Name; Result = (Grade $code $degraded); Detail = $detail })
}

# A stage whose snapshots the trace never captured is untested, not wrong — the two must not look
# the same in the table, or a thin trace reads as a broken port.
function Missing-Snapshot {
    param([string]$Stage)
    if (-not (Test-Path $snapshots)) { return "no snapshots in trace" }
    $match = Get-ChildItem $snapshots -Directory | Where-Object Name -like "*$Stage*"
    if ($match) { $null } else { "trace has no $Stage snapshot" }
}

$noDll = if (Test-Path $Dll) { $null } else { 'RustNative.dll not found — needs a game install' }
Invoke-Stage 'base layers' `
    -StageArgs @('layers', '--seed', "$Seed", '--size', "$Size", '--truth', $snapshots, '--dll', $Dll) `
    -SkipReason ($noDll ?? (Missing-Snapshot 'GenerateHeight'))

# --threads 0 fans out across cores; runtime/par.rs guarantees the result is identical to a serial run.
#
# --iter-truth only when the trace carries it: a whole-pipeline capture (-AllStages) sets the
# snapshot variables but not MAPX_EROSION_TRACE, and passing a path that does not exist exits 1 —
# reporting a stage whose height map came back EXACT as FAIL. The per-iteration cross-check is
# extra confidence, not the check itself.
$erosionArgs = @('erosion', '--size', "$Size", '--input', $snapshots, '--truth', $snapshots, '--threads', '0')
$erosionIn = Join-Path $Trace 'erosion/iterations.txt'
if (Test-Path $erosionIn) { $erosionArgs += @('--iter-truth', $erosionIn) }
Invoke-Stage 'GenerateErosion' `
    -StageArgs $erosionArgs `
    -SkipReason (Missing-Snapshot 'GenerateErosion')

# Truth is the stage snapshot, NOT the trace's paths.json: that is the world dump, written after
# later stages carve the rivers and re-sample their y onto the changed terrain. It agrees on x and z
# and is out by ~0.03-0.09 on y, which reads as a failing stage. See docs/guides/BIT-EXACT-METHOD.md section 3.
# A world with no rivers dumps no paths.json, and reading its absence as a diff failure reports the
# stage as broken when it was never testable: size 1000 generates zero rivers (PORT-SPEC §2), so the
# stage and its two samplers are only provable at 4500.
function Missing-Paths {
    $dir = Get-ChildItem $snapshots -Directory -ErrorAction SilentlyContinue |
        Where-Object Name -like '*GenerateRiverLayout' | Select-Object -Last 1
    if (-not $dir) { return $null }   # Missing-Snapshot already covers a trace with no snapshot.
    if (Test-Path (Join-Path $dir.FullName 'paths.json')) { $null } else { "no rivers at size $Size" }
}

Invoke-Stage 'GenerateRiverLayout' `
    -StageArgs @('rivers', '--size', "$Size", '--input', $snapshots, '--truth', $snapshots, '--dll', $Dll) `
    -SkipReason ($noDll ?? (Missing-Snapshot 'GenerateRiverLayout') ?? (Missing-Paths))

# The samplers and the walk are checked separately from the stage: `rivers` can only say the final
# paths differ, where these say which of 1.1M queries did and by how many ulps.
# An EMPTY fixture is missing, not present: the tools read zero records, report `0 / 0 (NaN%)` and
# exit 0, so a zero-byte file reads as a clean pass over nothing. `traces/1000-12345-linuxgate` ships
# heights.bin and normals.bin at 0 bytes and scored PASS that way until docs/status/COVERAGE.md §4 caught it.
function Missing-File {
    param([string]$Name)
    $path = Join-Path $Trace $Name
    if (-not (Test-Path $path)) { return "trace has no $Name" }
    if ((Get-Item $path).Length -eq 0) { return "trace has $Name but it is empty (0 bytes)" }
    $null
}

$noHeights = Missing-File 'heights.bin'
$inSnapshot = Missing-Snapshot 'GenerateRiverLayout'

Invoke-Stage 'GetNormal' `
    -StageArgs @('normals', '--size', "$Size", '--input', $snapshots, '--truth', (Join-Path $Trace 'normals.bin')) `
    -SkipReason ((Missing-File 'normals.bin') ?? $inSnapshot)

Invoke-Stage 'GetHeight' `
    -StageArgs @('heights', '--size', "$Size", '--input', $snapshots, '--truth', (Join-Path $Trace 'heights.bin')) `
    -SkipReason ($noHeights ?? $inSnapshot)

Invoke-Stage 'river walk' `
    -StageArgs @('walk', '--size', "$Size", '--input', $snapshots, '--truth', (Join-Path $Trace 'heights.bin'), '--dll', $Dll) `
    -SkipReason ($noDll ?? $noHeights ?? $inSnapshot)

# The placed positions come from a sibling trace: a monument capture is killed after the stage under
# study, so it never reaches the world dump. The sibling is found by (size, seed) rather than named,
# because a hardcoded 4500-1337 was silently scoring every trace — including size-1000 ones — against
# 4500's placements. Ambiguity is an error, not a first match: the pairing must be provable.
$here = Split-Path $Trace -Leaf
$siblings = @(Get-ChildItem (Split-Path $Trace -Parent) -Directory -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match "(^|-)$Size(-|$)" -and $_.Name -match "(^|-)$Seed(-|$)" -and
                   (Test-Path (Join-Path $_.FullName 'prefabs.json')) })
# The trace's own dump wins if it has one, then a name it is a suffixed variant of
# (25675327-4500-1337-rules -> 25675327-4500-1337). Anything still ambiguous is reported rather than guessed.
$best = @($siblings | Where-Object { $_.Name -eq $here })
if (-not $best) { $best = @($siblings | Where-Object { $here.StartsWith($_.Name) }) }
if (-not $best) { $best = $siblings }
$placed = if ($best.Count -eq 1) { Join-Path $best[0].FullName 'prefabs.json' } else { $null }
$noPlaced = switch ($best.Count) {
    0 { "no trace at seed $Seed size $Size with a prefabs.json" }
    1 { $null }
    default { "ambiguous placement truth: $($best.Name -join ', ')" }
}

# One row per captured order rather than a hardcoded 15: a capture scopes itself to whichever
# folders it was asked for, so the orders present are a property of the trace, not of this script.
# A trace with none of them yields no rows at all, which the `$orders.Count -eq 0` row makes visible.
$orders = @(Get-ChildItem $Trace -Filter 'monument-draws-*.bin' -ErrorAction SilentlyContinue |
    Where-Object Length -gt 0 |
    ForEach-Object { [int]($_.BaseName -replace '.*-', '') } | Sort-Object)
if ($orders.Count -eq 0) {
    Invoke-Stage 'PlaceMonuments' -StageArgs @() -SkipReason 'trace has no monument-draws-*.bin'
}
foreach ($order in $orders) {
    $stage = '{0:D3}-PlaceMonuments-in' -f $order
    Invoke-Stage "PlaceMonuments@$order" `
        -StageArgs @('replay', '--seed', "$Seed", '--size', "$Size", '--trace', $Trace, '--order', "$order", '--truth', $placed) `
        -SkipReason ((Missing-Snapshot $stage) ?? $noPlaced)
}

# Only the game's answers are a fixture: the designed pairs are deterministic, so they are
# regenerated here rather than committing 15 MB that `worldgen-lab gjk --out` reproduces exactly. The
# consequence is that questions and answers are bound by nothing but convention — editing
# designed_pairs() silently scores the port against answers to different boxes. So the answer file
# is chosen by matching its answer count to the regenerated question count (128 B per pair in,
# 4 B per answer out), across every trace rather than only this one: the pairs are designed, so a
# GJK capture belongs to no particular seed or size.
$gjkIn = Join-Path ([IO.Path]::GetTempPath()) 'mapx-gjk-in.bin'
& $exe gjk --out $gjkIn | Out-Null
$wanted = (Get-Item $gjkIn).Length / 128
$gjkHash = (Get-FileHash $gjkIn -Algorithm SHA256).Hash
$answers = @(Get-ChildItem $Trace -Filter 'gjk-out.bin' -ErrorAction SilentlyContinue |
    Where-Object { $_.Length / 4 -eq $wanted } |
    Where-Object {
        # A count match is weak — same pair count, different pairs scores fine and reads as a port
        # regression. Captures from probe-run.ps1 carry the hash of the questions they answered;
        # ones predating it are accepted on the count alone.
        $stamp = Join-Path $_.Directory.FullName 'gjk-in.sha256'
        (-not (Test-Path $stamp)) -or ((Get-Content $stamp -Raw).Trim() -eq $gjkHash)
    })
$here = Join-Path $Trace 'gjk-out.bin'
$noGjk = if ($answers) { $null } elseif (Test-Path $here) {
    # Untested, not wrong: answers to a different question set cannot score this port.
    "gjk-out.bin answers $((Get-Item $here).Length / 4) pairs, designed_pairs() now poses $wanted — recapture with -GjkInput"
} else { 'trace has no gjk-out.bin' }
Invoke-Stage 'OBB.SqrDistance' `
    -StageArgs @('gjk', '--input', $gjkIn, '--truth', $(if ($answers) { $answers[0].FullName } else { '' })) `
    -SkipReason $noGjk

# Every captured boundary, for stages ported against a whole-pipeline capture (-AllStages). The
# checks above are hand-written because each needs its own oracle; these need only the snapshot pair,
# so they are discovered rather than listed — a stage added to stages/registry.rs appears here with
# no edit to this script.
#
# A boundary whose class has no implementation prints "not ported" and is dropped: a 92-row table of
# SKIPs would bury the eight rows above, which are the ones with real oracles behind them.
foreach ($boundary in @(Get-ChildItem $snapshots -Directory -ErrorAction SilentlyContinue |
        Where-Object Name -like '*-in' | Sort-Object { [int]($_.Name -replace '^(\d+)-.*$', '$1') })) {
    if ($boundary.Name -notmatch '^(\d+)-(.+)-in$') { continue }
    $order = [int]$Matches[1]
    $class = $Matches[2]

    $output = & $exe stage --order $order --trace $Trace --size $Size 2>&1 | Out-String
    $code = $LASTEXITCODE
    if ($output -match 'not ported') { continue }

    $detail = ($output -split "`n" | Where-Object { $_ -cmatch 'EXACT|differ|LENGTH|NO CLAIM|ERROR|PARTIAL|\|d\||no .*\.bin' } |
        ForEach-Object { $_.Trim() }) -join '; '
    $reason = Untested-Reason -Output $output -Code $code
    $degraded = $output -cmatch $degradedNote
    if ($degraded -and $code -ne 0) { $detail = Add-DegradedDetail -Output $output -Detail $detail }
    [void]$results.Add([pscustomobject]@{
        Stage  = "$class@$order"
        Result = if ($reason) { 'SKIP' } else { (Grade $code $degraded) }
        Detail = $reason ?? $detail
    })
}

Write-Host ''
$build = if ($traceBuild) { "build $traceBuild" } else { 'build unknown' }
Write-Host "trace $Trace  (seed $Seed, size $Size, $build)" -ForegroundColor Cyan
$results | Format-Table -AutoSize -Property Stage, Result, Detail | Out-String -Width 200 | Write-Host

$failed = @($results | Where-Object Result -eq 'FAIL').Count
$stale = @($results | Where-Object Result -eq 'STALE').Count
$degradedRows = @($results | Where-Object Result -eq 'DEGRADED').Count
$skipped = @($results | Where-Object Result -eq 'SKIP').Count
$passed = @($results | Where-Object Result -eq 'PASS').Count

$colour = if ($failed -gt 0) { 'Red' } else { 'Green' }
$tally = "$passed passed, $failed failed, $skipped skipped"
if ($stale) { $tally += ", $stale stale (build $traceBuild, port targets $PortProtocol)" }
if ($degradedRows) { $tally += ", $degradedRows degraded (this trace cannot settle them — see the row detail)" }
Write-Host $tally -ForegroundColor $colour
exit $failed
