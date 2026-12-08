<#
.SYNOPSIS
Drives a seed plan through one server process and reports whether repeated seeds produced identical
worlds.

.DESCRIPTION
Step 1 of process-reuse — see ../README.md for the seven re-entrancy blockers this tests and why the
control run must pass first.

Run the control before trusting any A/B/A result:

    rerun.ps1 -Plan 1337,1337        # must be GREEN — proves per-run determinism
    rerun.ps1 -Plan 1337,4242,1337   # the real test — proves no state leaks across seeds

A red control and a red A/B/A look identical in the log but mean completely different things.

.EXAMPLE
pwsh -File process-reuse/scripts/rerun.ps1 -Plan 1337,4242,1337 -Size 1000
#>
param(
    # Seeds to generate in order, first one via +server.seed. Repeat a seed to create a comparison.
    [Parameter(Mandatory)][string]$Plan,
    [int]$Size = 1000,
    [string]$ServerDir,
    [int]$TimeoutMinutes = 30,
    # Hash the terrain maps after every stage so a mismatch names the stage that caused it rather
    # than only the end state. Costs seconds per run; use once a plan has already come back RED.
    [switch]$StageHash,
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$repo = Resolve-Path "$PSScriptRoot/../.."
if (-not $ServerDir) { . "$repo/scripts/paths.ps1"; $ServerDir = $RustServerDir }

# Through `pwsh -File` every argument arrives as a string, and [int[]] would coerce "1337,1337" to
# the single int 13371337 — the same trap documented in probe-run.ps1.
$seeds = @($Plan -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ } | ForEach-Object {
    $seed = 0
    if (-not [uint32]::TryParse($_, [ref]$seed)) { Write-Error "not a seed: '$_'"; exit 1 }
    $seed
})
if ($seeds.Count -lt 2) { Write-Error "-Plan needs at least two seeds"; exit 1 }
if (($seeds | Select-Object -Unique).Count -eq $seeds.Count) {
    Write-Error "-Plan repeats no seed, so nothing can be compared — try -Plan $($seeds[0]),$($seeds[1]),$($seeds[0])"
    exit 1
}

$exe = Join-Path $ServerDir $(if ($IsLinux) { 'RustDedicated' } else { 'RustDedicated.exe' })
$harmony = Join-Path $ServerDir 'HarmonyMods'
$outDir = Join-Path $ServerDir 'mapx-rerun'
$identity = "mapx-rerun-" + (Get-Date -Format 'yyyyMMddHHmmss')
$log = Join-Path $repo "traces/rerun-$($seeds -join '-')-$Size-server.log"
$resultLog = Join-Path $outDir 'rerun.log'

if (-not (Test-Path $exe)) { Write-Error "no server at $exe"; exit 1 }

$isControl = ($seeds | Select-Object -Unique).Count -eq 1
Write-Host "plan $($seeds -join ' -> ')  size $Size" -ForegroundColor Cyan
Write-Host "  mode     $(if ($isControl) { 'CONTROL (per-run determinism)' } else { 'A/B/A (cross-seed state leakage)' })"
Write-Host "  server   $ServerDir"
Write-Host "  identity $identity"

if ($DryRun) { Write-Host "`ndry run — nothing launched" -ForegroundColor Yellow; exit 0 }

Write-Host "`nbuilding harness..." -ForegroundColor DarkGray
$env:RUST_MANAGED_DIR = Join-Path $ServerDir 'RustDedicated_Data/Managed'
dotnet build "$repo/process-reuse/harness" -c Release --nologo -v quiet | Out-Null
if ($LASTEXITCODE -ne 0) { Write-Error "harness build failed — refusing to run with a stale DLL"; exit 1 }
Copy-Item "$repo/process-reuse/harness/bin/Release/netstandard2.1/MapExplorer.Rerun.dll" $harmony -Force

# The WorldProbe patches all 90 stages and writes traces per run; leaving it loaded would triple the
# wall time and add its own static state to whatever the A/B/A test is trying to isolate.
$parked = @()
Get-ChildItem $harmony -Filter '*.dll' -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -ne 'MapExplorer.Rerun.dll' } | ForEach-Object {
        $to = "$($_.FullName).parked"
        Move-Item $_.FullName $to -Force
        $parked += @{ From = $to; To = $_.FullName }
    }
if ($parked.Count) { Write-Host "  parked $($parked.Count) other mod(s)" -ForegroundColor DarkGray }

if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }

$server = $null
try {
    $env:MAPX_RERUN = $seeds -join ','
    Remove-Item Env:MAPX_BARRIER -ErrorAction SilentlyContinue
    if ($StageHash) { $env:MAPX_RERUN_STAGEHASH = '1' } else { Remove-Item Env:MAPX_RERUN_STAGEHASH -ErrorAction SilentlyContinue }

    $arguments = @(
        '-batchmode', '-nographics', '-logfile', "`"$log`"",
        '+server.identity', $identity,
        '+server.seed', "$($seeds[0])",
        '+server.worldsize', "$Size",
        '+server.level', '"Procedural Map"',
        # Both default on since 26139947 and publish the map to files.facepunch.com.
        '+server.autouploadmap', 'false',
        '+server.autouploadmapimages', 'false'
    )

    Write-Host "`nrunning $($seeds.Count) generations (log: $log)..." -ForegroundColor DarkGray
    $server = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory $ServerDir -PassThru

    $deadline = (Get-Date).AddMinutes($TimeoutMinutes)
    $seen = 0
    while ($true) {
        if (Test-Path $resultLog) {
            $lines = @(Get-Content $resultLog -ErrorAction SilentlyContinue | Where-Object { $_ -match 'rerun RESULT' })
            # Echo progress as it lands rather than only at the end — a 4500 plan runs for an hour.
            if ($lines.Count -gt $seen) {
                $lines[$seen..($lines.Count - 1)] | ForEach-Object { Write-Host "  $_" -ForegroundColor DarkGray }
                $seen = $lines.Count
            }
            if ($lines -match 'DONE') { break }
        }
        if ($server.HasExited) { Write-Error "server exited (code $($server.ExitCode)) before finishing — see $log"; break }
        if ((Get-Date) -gt $deadline) { Write-Error "timed out after $TimeoutMinutes min — see $log"; break }
        Start-Sleep -Seconds 5
    }
}
finally {
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    Remove-Item Env:MAPX_RERUN -ErrorAction SilentlyContinue
    foreach ($p in $parked) { Move-Item $p.From $p.To -Force -ErrorAction SilentlyContinue }
}

$destination = Join-Path $repo "traces/rerun-$($seeds -join '-')-$Size"
New-Item -ItemType Directory -Force $destination | Out-Null
if (Test-Path $outDir) { Copy-Item -Recurse -Force "$outDir/*" $destination }

$uploads = @(Select-String -Path $log -Pattern 'uploaded to backend' -SimpleMatch -ErrorAction SilentlyContinue)
if ($uploads) {
    $uploads | ForEach-Object { Write-Host "UPLOADED: $($_.Line)" -ForegroundColor Red }
    Write-Error "the server uploaded to Facepunch's backend despite +server.autouploadmap(images) false"; exit 1
}

if (-not (Test-Path $resultLog)) { Write-Error "no rerun.log — the harness never loaded; check $log"; exit 1 }

$results = @(Get-Content $resultLog | Where-Object { $_ -match 'rerun RESULT' })
Write-Host "`nresults:" -ForegroundColor Cyan
$results | ForEach-Object {
    $colour = if ($_ -match 'MISMATCH|INVALID|RED') { 'Red' } elseif ($_ -match 'MATCH|GREEN') { 'Green' } else { 'Gray' }
    Write-Host "  $_" -ForegroundColor $colour
}

if ($results -match 'VERDICT GREEN') {
    if ($isControl) { Write-Host "`nCONTROL PASSED — generation is deterministic run-to-run. Now run the A/B/A plan." -ForegroundColor Green }
    else { Write-Host "`nA/B/A PASSED — no state leaks across seeds; one warm process can serve many." -ForegroundColor Green }
    exit 0
}

if ($isControl) {
    Write-Host "`nCONTROL FAILED — generation is not even repeatable in-process. Fix this before reading any A/B/A result." -ForegroundColor Red
} else {
    Write-Host "`nA/B/A FAILED — state leaks across seeds. The diverged parts above name the leak; blocker 6 is the prime suspect." -ForegroundColor Red
}
exit 1
