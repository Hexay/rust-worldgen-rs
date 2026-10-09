<#
.SYNOPSIS
Maps per hour as a function of concurrent single-threaded workers.

.DESCRIPTION
The fleet question docs/perf/PERF-EROSION.md never asks: that file optimises one generation's latency, and
throughput on a box is a different curve. K independent `--threads 1` processes carry no barrier
overhead and no Amdahl tail, so where the threaded build scales 4.3x on 16 threads, K processes
scale until they exhaust a shared resource — DRAM bandwidth, then L3, then RAM.

Where the curve bends is the answer to two questions at once:

  - How many workers to run per box, which is the sizing number.
  - Whether §10's tiling is worth 6% or 2-3x. A curve that flattens early says the passes are
    stalled on memory and tiling has room; one that stays linear to 16 says they are not.

Size matters more than usual here because `height_res` is the NEAREST power of two capped at 4096
(terrain.rs:55), so the working set has three values, not a continuum: res 1025 (57 MB, inside the
7800X3D's 96 MB L3), res 2049 (227 MB, straddling it), res 4097 (906 MB, nine times over). Size 3000
is the informative one — it is where the crossing happens and it costs a quarter of 4500's RAM.

Interleaved by repeat, not by worker count: §10's scaling curve died because the arms were run in
blocks and a background load drifted between them. Every K is measured once per round so a drift
hits all arms alike, and the spread across rounds is reported so a contaminated run is visible
rather than averaged away.

.EXAMPLE
pwsh -File scripts/perf/throughput.ps1 -Size 3000
pwsh -File scripts/perf/throughput.ps1 -Size 1000 -Workers '1,2,4,8,12,16' -Repeats 3
pwsh -File scripts/perf/throughput.ps1 -Size 4500 -Workers '1,2,4' -Json out/tp-4500.json
#>
param(
    # 'cost' runs the seed-disqualification pipeline — base layers, erosion, river layout — and its
    # answer is candidates/hour. 'map' runs the whole `chain` walk with `--no-score`, and its answer
    # is maps/hour. They are different questions with different bottlenecks: a candidate is ~92%
    # erosion and hits the memory wall almost immediately, a full map is ~31% erosion and does not.
    # Quoting one as the other is the mistake this parameter exists to stop.
    [ValidateSet('cost', 'map')]
    [string]$Driver = 'cost',
    # 'map' only, and required for it: `chain` replays a captured trace, so every worker generates
    # THAT world. Distinct-seed workers are not available here — see the note in Measure-Round.
    [string]$Trace,
    [int]$Size = 1000,
    # A string, not [int[]]: `pwsh -File` passes every argument as a literal, so an array parameter
    # binds "1,2,4,8" as ONE element and the preflight filter then silently drops the whole curve.
    [string]$Workers = '1,2,4,8,12,16',
    [int]$Repeats = 3,
    [int]$Seed = 1337,
    # 'cost' only: stop simulating erosion below this depth (docs/perf/PERF-EROSION.md §18). The fleet question
    # the stage-level 1.28x cannot answer — a traffic cut only becomes throughput if the bus is what
    # was binding, and at K>1 it may not be.
    [double]$Freeze = 0,
    # Per worker. 1 is the point; raise it only to A/B the fleet against the threaded build.
    [int]$Threads = 1,
    [string]$Exe,
    [string]$Json,
    # Physical RAM left unclaimed. Paging turns this measurement into one of swap latency and there
    # is nothing in the output that would reveal it, so the guard clamps K instead of trusting it.
    [double]$ReserveGB = 3.0,
    [switch]$NoAffinity,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$repo = Resolve-Path "$PSScriptRoot/../.."
# `chain` is in worldgen, `cost` in worldgen-lab.
if (-not $Exe) {
    $bin = if ($Driver -eq 'map') { 'worldgen.exe' } else { 'worldgen-lab.exe' }
    $Exe = Join-Path $repo "worldgen/target/release/$bin"
}
if (-not (Test-Path $Exe)) { Write-Error "no binary at $Exe - run: cargo build --release"; exit 1 }

function Get-ClosestPow2 {
    param([int]$Value)
    $low = 1
    while ($low * 2 -lt $Value) { $low *= 2 }
    $high = $low * 2
    if (($Value - $low) -lt ($high - $Value)) { $low } else { $high }
}

function Get-Median {
    param([double[]]$Values)
    $sorted = $Values | Sort-Object
    $n = $sorted.Count
    if ($n -eq 0) { return 0 }
    if ($n % 2) { $sorted[[int](($n - 1) / 2)] } else { ($sorted[$n / 2 - 1] + $sorted[$n / 2]) / 2 }
}

function Get-FreeMB {
    [Math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB, 0)
}

# 54 B/cell across erosion's ten live arrays (erosion.rs footprint()), plus the base layers and the
# binary itself. Measured 63.9 MB at res 1025 and 995 MB at res 4097, which this reproduces to ~5%.
$res = [Math]::Min((Get-ClosestPow2 $Size), 4096) + 1
$cells = [double]$res * $res
$perWorkerMB = [Math]::Round(($cells * 54 / 1MB) + 12, 0)
if ($Driver -eq 'map' -and $Freeze -gt 0) {
    Write-Error "-Freeze is 'cost' only: the chain driver passes freeze: None, so the flag would be silently ignored"; exit 1
}
if ($Driver -eq 'map') {
    if (-not $Trace) { Write-Error "-Driver map needs -Trace <dir>"; exit 1 }
    if (-not (Test-Path $Trace)) { Write-Error "no trace at $Trace"; exit 1 }
    $Trace = (Resolve-Path $Trace).Path
    # The walk carries the erosion arrays plus the dump readers and the accumulated world, so the
    # fleet estimate has to use the WALK's peak and not the stage's. 1.03 GB measured at 4500
    # (PERF-CHAIN, after `prefab::monument::read` moved to `deflated_file`) against erosion's own 876 MB.
    # Was 1.75 while the readers still held whole `Value` trees; leaving it there now clamps K to
    # roughly half the fleet the box can actually hold.
    $perWorkerMB = [Math]::Round($perWorkerMB * 1.18, 0)
}

# The unit is the driver's, and saying so is not cosmetic: this script printed "maps/hour" while
# running `cost` from the day it was written, and PERF-CHAIN had to carry a paragraph correcting it.
$unit = if ($Driver -eq 'map') { 'maps/hour' } else { 'candidates/hour' }
$rate = if ($Driver -eq 'map') { 'maps/h' } else { 'cand/h' }

Write-Host ("throughput  driver {0}  size {1}  res {2}  {3:N0} cells  ~{4} MB/worker  -> {5}" -f $Driver, $Size, $res, $cells, $perWorkerMB, $unit) -ForegroundColor Cyan

# --- preflight -------------------------------------------------------------------------------

$freeMB = Get-FreeMB
$budgetMB = $freeMB - ($ReserveGB * 1024)
$affordable = [Math]::Max(1, [Math]::Floor($budgetMB / $perWorkerMB))

$requested = @($Workers -split ',' | ForEach-Object { [int]$_.Trim() } | Sort-Object -Unique)
$dropped = @($requested | Where-Object { $_ -gt $affordable })
$plan = @($requested | Where-Object { $_ -le $affordable })
if ($Force -and $dropped) { $plan = $requested; $dropped = @() }
if (-not $plan) { Write-Error "cannot fit even one worker: ${freeMB} MB free, need ${perWorkerMB} MB + ${ReserveGB} GB reserve"; exit 1 }

Write-Host ("  {0:N0} MB free, {1} GB reserved -> at most {2} concurrent workers" -f $freeMB, $ReserveGB, $affordable)
if ($dropped) {
    Write-Host ("  DROPPED K = {0} - will not fit. The curve stops at {1} and its knee may be past the end." -f ($dropped -join ', '), ($plan[-1])) -ForegroundColor Yellow
}

# §10: the erosion numbers from the second half of that session are contaminated, and the cause was
# another process on the box. Naming it in the output is the difference between a result and a story.
$noise = @()
foreach ($name in 'RustDedicated', 'cargo', 'rustc', 'worldgen', 'worldgen-lab', 'link') {
    $found = @(Get-Process -Name $name -ErrorAction SilentlyContinue)
    if ($found) { $noise += ("{0} x{1} ({2:N0} MB)" -f $name, $found.Count, (($found | Measure-Object WorkingSet64 -Sum).Sum / 1MB)) }
}
$claude = @(Get-Process -Name 'claude' -ErrorAction SilentlyContinue)
if ($claude.Count -gt 2) { $noise += ("claude x{0} - a concurrent session builds against this repo" -f $claude.Count) }
if ($noise) {
    Write-Host "  CONTAMINATED - other load on the box:" -ForegroundColor Red
    $noise | ForEach-Object { Write-Host "    $_" -ForegroundColor Red }
    Write-Host "  Numbers below are not comparable to a quiet run. Stop these first." -ForegroundColor Red
    if (-not $Force) { Write-Error "refusing to measure on a loaded box - pass -Force to override"; exit 1 }
}

# --- measure ---------------------------------------------------------------------------------

$outDir = Join-Path ([IO.Path]::GetTempPath()) 'mapx-throughput'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$logical = [Environment]::ProcessorCount

# Physical cores first: on an 8c/16t part logical 0,2,4.. are distinct cores, so K<=8 never shares
# an SMT pair. Sharing one would read as a bandwidth wall when it is a front-end one.
function Get-AffinityMask {
    param([int]$Index)
    $slot = ($Index * 2) % $logical + [Math]::Floor(($Index * 2) / $logical)
    [IntPtr](1 -shl ($slot % $logical))
}

function Measure-Round {
    param([int]$K, [int]$Round)
    $procs = @()
    $started = Get-Date
    for ($i = 0; $i -lt $K; $i++) {
        # Distinct seed per worker: identical seeds would be a fair test of nothing, and
        # erosion_splat's content-hashed cache could turn a repeat into a file read.
        $workerSeed = $Seed + ($Round * 1000) + $i
        # 'map' hands every worker the same trace, because that is the only world `chain` can build.
        # Two consequences to hold: the workers share a page cache for the patch reads, which makes
        # the I/O side OPTIMISTIC, and erosion_splat's content-hashed cache could serve a repeat from
        # disk. Neither touches the compute or the DRAM traffic, which is what the curve is about.
        $argv = if ($Driver -eq 'map') {
            @('chain', '--no-score', '--trace', $Trace, '--size', "$Size", '--threads', "$Threads")
        } else {
            $a = @('cost', '--seed', "$workerSeed", '--size', "$Size", '--threads', "$Threads")
            if ($Freeze -gt 0) { $a += @('--freeze', "$Freeze") }
            $a
        }
        $p = Start-Process -FilePath $Exe -PassThru -NoNewWindow `
            -ArgumentList $argv `
            -WorkingDirectory (Join-Path $repo 'worldgen') `
            -RedirectStandardOutput (Join-Path $outDir "k$K-r$Round-w$i.txt") `
            -RedirectStandardError  (Join-Path $outDir "k$K-r$Round-w$i.err")
        if (-not $NoAffinity -and $K -le $logical) {
            try { $p.ProcessorAffinity = Get-AffinityMask -Index $i } catch { }
        }
        $procs += $p
    }

    $floorMB = $ReserveGB * 1024 * 0.5
    $paged = $false
    while ($procs | Where-Object { -not $_.HasExited }) {
        if ((Get-FreeMB) -lt $floorMB) { $paged = $true }
        Start-Sleep -Milliseconds 500
    }
    $procs | ForEach-Object { $_.WaitForExit() }
    $wall = ((Get-Date) - $started).TotalSeconds
    $failed = @($procs | Where-Object { $_.ExitCode -ne 0 }).Count

    [pscustomobject]@{ K = $K; Wall = $wall; Failed = $failed; Paged = $paged }
}

$samples = @()
Write-Host ''
for ($round = 1; $round -le $Repeats; $round++) {
    foreach ($k in $plan) {
        $r = Measure-Round -K $k -Round $round
        $samples += $r
        $flag = if ($r.Failed) { " {0} FAILED" -f $r.Failed } elseif ($r.Paged) { ' PAGED' } else { '' }
        Write-Host ("  round {0}  K={1,-3} {2,7:N1}s  {3,7:N1} {5}{4}" -f $round, $k, $r.Wall, ($k / $r.Wall * 3600), $flag, $rate)
    }
}

# --- report ----------------------------------------------------------------------------------

$rows = foreach ($k in $plan) {
    $walls = @($samples | Where-Object K -eq $k | ForEach-Object { $_.Wall })
    $median = Get-Median $walls
    [pscustomobject]@{
        K            = $k
        MedianWall   = [Math]::Round($median, 1)
        SpreadPct    = if ($walls.Count -gt 1 -and $median -gt 0) { [Math]::Round((($walls | Measure-Object -Maximum).Maximum - ($walls | Measure-Object -Minimum).Minimum) / $median * 100, 0) } else { 0 }
        MapsPerHour  = [Math]::Round($k / $median * 3600, 1)
        Failed       = @($samples | Where-Object { $_.K -eq $k -and $_.Failed }).Count
        Paged        = @($samples | Where-Object { $_.K -eq $k -and $_.Paged }).Count
    }
}

$base = ($rows | Where-Object K -eq $plan[0]).MapsPerHour
$rows = $rows | ForEach-Object {
    $_ | Add-Member -NotePropertyName Scaling -NotePropertyValue ([Math]::Round($_.MapsPerHour / $base, 2)) -PassThru
} | ForEach-Object {
    $_ | Add-Member -NotePropertyName Efficiency -NotePropertyValue ([Math]::Round($_.Scaling / ($_.K / $plan[0]), 2)) -PassThru
}

Write-Host ''
Write-Host ("size {0} (res {1}), {2} threads/worker, median of {3}" -f $Size, $res, $Threads, $Repeats) -ForegroundColor Cyan
$rows | Format-Table -AutoSize @(
    @{ L = 'workers'; E = 'K' }
    @{ L = 'wall (s)'; E = 'MedianWall'; A = 'right' }
    @{ L = 'spread'; E = { "$($_.SpreadPct)%" }; A = 'right' }
    @{ L = $unit; E = 'MapsPerHour'; A = 'right' }
    @{ L = 'scaling'; E = { "$($_.Scaling)x" }; A = 'right' }
    @{ L = 'efficiency'; E = { "$($_.Efficiency)x" }; A = 'right' }
    @{ L = 'bad'; E = { if ($_.Failed -or $_.Paged) { "$($_.Failed)f $($_.Paged)p" } else { '' } } }
)

$best = ($rows | Sort-Object MapsPerHour -Descending)[0]
Write-Host ("  peak {0:N1} {3} at K={1} ({2}x over one worker)" -f $best.MapsPerHour, $best.K, $best.Scaling, $unit)
$widest = ($rows | Sort-Object SpreadPct -Descending)[0]
if ($widest.SpreadPct -gt 15) {
    Write-Host ("  spread reaches {0}% at K={1} - wider than most of the effect. Re-run on a quiet box before believing the shape." -f $widest.SpreadPct, $widest.K) -ForegroundColor Yellow
}
if ($dropped) { Write-Host ("  curve truncated at K={0}; K = {1} never ran." -f $plan[-1], ($dropped -join ', ')) -ForegroundColor Yellow }

if ($Json) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Json) | Out-Null
    [pscustomobject]@{
        size = $Size; heightRes = $res; threadsPerWorker = $Threads; repeats = $Repeats
        perWorkerMB = $perWorkerMB; freeMBAtStart = $freeMB
        droppedWorkerCounts = $dropped; contaminants = $noise
        rows = $rows; samples = $samples
    } | ConvertTo-Json -Depth 5 | Set-Content $Json
    Write-Host "  wrote $Json"
}
