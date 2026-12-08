<#
.SYNOPSIS
Peak memory of one worldgen, for the port and for the game, on the same box. Windows and Linux.

.DESCRIPTION
Answers docs/history/PORT-STATUS.md §G.2 — "memory at 4500, measure it before sizing a worker" — and
the sibling question for the server, which is what a snapshot/restore fleet is sized against.

Every figure here is an OS-maintained high-water mark, not a sample: they only ever grow, so polling
at 250 ms reports the true peak no matter how brief the spike. The poll only has to land once before
the process exits, which is why the loop reads the counters rather than computing a max over
instantaneous usage.

WHICH NUMBER TO SIZE A WORKER ON DIFFERS BY PLATFORM, and the difference is not cosmetic:

- Windows: peak COMMIT (private bytes). Windows trims the working set under pressure, so working
  set reads low on a loaded box and would under-size the worker.
- Linux: peak RSS, from VmHWM in /proc/<pid>/status. There is no per-process commit charge to read —
  Linux overcommits and accounts on fault — so no commit column is printed rather than inventing
  one. VmHWM is the right number here precisely because Linux does not trim the way Windows does.

Under cgroup v2 the script also reports memory.peak when it can read it. That is the number a
container limit is actually set from, and it covers the whole cgroup rather than one process — so it
includes this script and anything else sharing the cgroup, and it is reported separately for that
reason. See docs/deploy/WORKER-HARDWARE.md.

.EXAMPLE
pwsh -File scripts/perf/mem.ps1 -Mode port   -Seed 1337 -Size 4500
pwsh -File scripts/perf/mem.ps1 -Mode server -Seed 1337 -Size 1000
#>
param(
    [Parameter(Mandatory)][ValidateSet('port', 'server')][string]$Mode,
    [Parameter(Mandatory)][int]$Seed,
    [Parameter(Mandatory)][int]$Size,
    [int]$Threads = 0,
    [string]$ServerDir = $(. "$PSScriptRoot/../paths.ps1"; $RustServerDir),
    [int]$TimeoutMinutes = 30,
    # An alternate worldgen-lab binary to measure — a build under its own CARGO_TARGET_DIR, so an A/B
    # against the committed binary does not need the repo's target/ (which a concurrent session
    # may hold open).
    [string]$Exe,
    [string]$Json
)

$ErrorActionPreference = 'Stop'
$repo = Resolve-Path "$PSScriptRoot/../.."

# Peak working set / RSS and, on Windows only, peak commit. Returns $null once the process is gone,
# which the caller treats as "the last sample stands".
function Get-PeakSample {
    param([System.Diagnostics.Process]$Process)
    if ($IsLinux) {
        $status = "/proc/$($Process.Id)/status"
        if (-not (Test-Path $status)) { return $null }
        try {
            # VmHWM, not VmPeak: VmPeak is peak VIRTUAL size and counts reservations the process
            # never faulted in, which for a Rust binary is wildly larger than anything it used.
            $line = (Get-Content $status -ErrorAction Stop) -match '^VmHWM:'
        } catch {
            return $null
        }
        # The file existing but holding no parseable VmHWM is a bug in this script, not a process
        # that exited — say so instead of returning a zero that reads as "used no memory".
        if (-not $line) { throw "no VmHWM line in $status — /proc format not as expected" }
        if ($line[0] -notmatch '(\d+)\s*kB') { throw "cannot parse VmHWM from: $($line[0])" }
        return @{ WorkingSet = [int64]$Matches[1] * 1024; Commit = 0L }
    }
    try {
        $Process.Refresh()
        return @{ WorkingSet = $Process.PeakWorkingSet64; Commit = $Process.PeakPagedMemorySize64 }
    } catch {
        return $null
    }
}

# cgroup v2's own high-water mark, when this is running inside one. Whole-cgroup, not per-process.
function Get-CgroupPeak {
    if (-not $IsLinux) { return 0L }
    foreach ($path in @('/sys/fs/cgroup/memory.peak', '/sys/fs/cgroup/memory.max_usage_in_bytes')) {
        if (Test-Path $path) {
            try {
                $raw = (Get-Content $path -Raw -ErrorAction Stop).Trim()
                if ($raw -match '^\d+$') { return [int64]$raw }
            } catch { }
        }
    }
    return 0L
}

function Watch-Peak {
    param(
        [System.Diagnostics.Process]$Process,
        [scriptblock]$Done,
        [datetime]$Deadline
    )
    $peakWorkingSet = 0L
    $peakCommit = 0L
    $finished = $false
    while (-not $Process.HasExited) {
        $sample = Get-PeakSample -Process $Process
        if ($null -eq $sample) { break }   # exited mid-read; the last sample stands
        $peakWorkingSet = [Math]::Max($peakWorkingSet, $sample.WorkingSet)
        $peakCommit = [Math]::Max($peakCommit, $sample.Commit)
        if ((& $Done)) { $finished = $true; break }
        if ((Get-Date) -gt $Deadline) { break }
        Start-Sleep -Milliseconds 250
    }
    [pscustomobject]@{
        PeakWorkingSetMB = [Math]::Round($peakWorkingSet / 1MB, 1)
        PeakCommitMB     = [Math]::Round($peakCommit / 1MB, 1)
        Finished         = $finished -or $Process.HasExited
    }
}

$started = Get-Date
$deadline = $started.AddMinutes($TimeoutMinutes)

if ($Mode -eq 'port') {
    $default = Join-Path $repo $(if ($IsLinux) { 'worldgen/target/release/worldgen-lab' }
                                 else { 'worldgen/target/release/worldgen-lab.exe' })
    $exe = if ($Exe) { $Exe } else { $default }
    if (-not (Test-Path $exe)) { Write-Error "no worldgen-lab binary at $exe — run: cargo build --release"; exit 1 }
    $out = Join-Path ([IO.Path]::GetTempPath()) "mapx-cost-$Size-$Seed.txt"
    $process = Start-Process -FilePath $exe `
        -ArgumentList @('cost', '--seed', "$Seed", '--size', "$Size", '--threads', "$Threads") `
        -WorkingDirectory (Join-Path $repo 'worldgen') -PassThru -NoNewWindow `
        -RedirectStandardOutput $out
    $peak = Watch-Peak -Process $process -Done { $false } -Deadline $deadline
    $process.WaitForExit()
    $label = "port cost (layers + erosion + river layout)"
    Get-Content $out | Write-Host
}
else {
    $exe = Join-Path $ServerDir $(if ($IsLinux) { 'RustDedicated' } else { 'RustDedicated.exe' })
    if (-not (Test-Path $exe)) { Write-Error "no RustDedicated at $exe"; exit 1 }

    # Fresh identity every run: a reused one has a cached .map and WorldSetup loads instead of
    # generating, which reads as a suspiciously cheap map rather than as a skipped run.
    $identity = "mapx-mem-$Size-$Seed-" + (Get-Date -Format 'yyyyMMddHHmmss')
    $log = Join-Path $repo "traces/mem-$Size-$Seed-server.log"
    $mapDir = Join-Path $ServerDir "server/$identity"

    # No probe: its snapshots are hundreds of MB of buffers this measurement would then attribute to
    # worldgen. Talos mods are moved aside for the same reason.
    $harmony = Join-Path $ServerDir 'HarmonyMods'
    $parked = @()
    Get-ChildItem $harmony -Filter '*.dll' -ErrorAction SilentlyContinue | ForEach-Object {
        $to = "$($_.FullName).parked"
        Move-Item $_.FullName $to -Force
        $parked += @{ From = $to; To = $_.FullName }
    }

    $process = $null
    try {
        $arguments = @(
            '-batchmode', '-nographics', '-logfile', "`"$log`"",
            '+server.identity', $identity,
            '+server.seed', "$Seed",
            '+server.worldsize', "$Size",
            '+server.level', '"Procedural Map"',
            # Both default on since 26139947 and publish the map to files.facepunch.com.
            '+server.autouploadmap', 'false',
            '+server.autouploadmapimages', 'false'
        )
        $process = Start-Process -FilePath $exe -ArgumentList $arguments `
            -WorkingDirectory $ServerDir -PassThru
        # The .map lands at WorldSerialization.Save, the last thing generation does. Stopping there
        # keeps entity spawn and networking out of the peak.
        $peak = Watch-Peak -Process $process -Deadline $deadline -Done {
            (Test-Path $mapDir) -and @(Get-ChildItem $mapDir -Filter '*.map' -ErrorAction SilentlyContinue).Count -gt 0
        }
    }
    finally {
        if ($process -and -not $process.HasExited) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        }
        foreach ($p in $parked) { Move-Item $p.From $p.To -Force -ErrorAction SilentlyContinue }
    }
    $label = "RustDedicated (boot + full 91-stage generation)"
    $uploads = @(Select-String -Path $log -Pattern 'uploaded to backend' -SimpleMatch -ErrorAction SilentlyContinue)
    $uploads | ForEach-Object { Write-Host "UPLOADED: $($_.Line)" -ForegroundColor Red }
}

$cgroup = Get-CgroupPeak
$seconds = [Math]::Round(((Get-Date) - $started).TotalSeconds, 1)

# A completed run that measured nothing means every poll missed the process — the counters were
# never read, not that the process was free. Reporting 0.0 MB would be worse than failing.
if ($peak.Finished -and $peak.PeakWorkingSetMB -le 0) {
    Write-Host ''
    Write-Error ("measured 0 MB over {0:N1}s — the process was never sampled. On Linux check that " -f $seconds) `
        -ErrorAction Continue
    Write-Host "  /proc/<pid>/status was readable for the child; on Windows check the process handle."
    exit 2
}
Write-Host ''
Write-Host ("{0}  seed {1} size {2}" -f $label, $Seed, $Size) -ForegroundColor Cyan
if ($IsLinux) {
    Write-Host ("  peak RSS (VmHWM)   {0,10:N1} MB   <- size the worker on this" -f $peak.PeakWorkingSetMB)
    if ($cgroup -gt 0) {
        Write-Host ("  cgroup memory.peak {0,10:N1} MB   whole cgroup, not just this process" -f ([Math]::Round($cgroup / 1MB, 1)))
    }
} else {
    Write-Host ("  peak working set   {0,10:N1} MB" -f $peak.PeakWorkingSetMB)
    Write-Host ("  peak commit        {0,10:N1} MB   <- size the worker on this" -f $peak.PeakCommitMB)
}
Write-Host ("  wall               {0,10:N1} s" -f $seconds)
if (-not $peak.Finished) { Write-Host "  INCOMPLETE — timed out at $TimeoutMinutes min" -ForegroundColor Red }

if ($Json) {
    [pscustomobject]@{
        mode = $Mode; seed = $Seed; size = $Size
        platform = $(if ($IsLinux) { 'linux' } else { 'windows' })
        peakWorkingSetMB = $peak.PeakWorkingSetMB
        # Zero on Linux: there is no per-process commit charge to read. Consumers must not read
        # a 0 here as "used no memory".
        peakCommitMB = $peak.PeakCommitMB
        cgroupPeakMB = $(if ($cgroup -gt 0) { [Math]::Round($cgroup / 1MB, 1) } else { $null })
        seconds = $seconds
        finished = $peak.Finished
    } | ConvertTo-Json | Set-Content $Json
}

if ($uploads) { Write-Host "  FAIL — the server uploaded to Facepunch's backend" -ForegroundColor Red; exit 1 }
if ($peak.Finished) { exit 0 } else { exit 1 }
