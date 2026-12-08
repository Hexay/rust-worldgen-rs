# Does a .map load on an unmodified dedicated server? Boots RustDedicated with +server.levelurl
# pointing at the map, waits for "Server startup complete" or a failure, always shuts it down.
#
#   pwsh -File scripts/verify/serverload.ps1 -Map out.map [-ServerDir <full install under C:/rust-builds>]
#
# PASS needs all of: the server said it loaded a custom map from our URL, reached
# "Server startup complete", and the copy it cached is byte-identical to ours.
# Exit: 0 PASS, 1 FAIL, 2 could not run (another server running, low commit, bad input).
# One server at a time; never leaves one running. HarmonyMods/*.dll are parked for the run (stock
# server) and restored in `finally`. See docs/guides/CUSTOM-POSTPROCESS.md.
param(
    [Parameter(Mandatory)][string]$Map,
    [string]$ServerDir,
    [int]$TimeoutMinutes = 30,
    [double]$MinFreeCommitGB = 12,
    [ValidateSet('http', 'file')][string]$Transport = 'http',
    [int]$Port = 28215,
    [int]$HttpPort = 28290,
    [int]$TailLines = 30,
    [switch]$Keep
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../paths.ps1"
if (-not $ServerDir) { $ServerDir = $RustServerDir }

function Blocked([string]$why) { Write-Host "BLOCKED: $why" -ForegroundColor Yellow; exit 2 }

$exe = Join-Path $ServerDir 'RustDedicated.exe'
if (-not (Test-Path $exe)) { Blocked "no RustDedicated.exe in $ServerDir" }
if (-not (Test-Path $Map)) { Blocked "no map at $Map" }
$Map = (Resolve-Path $Map).Path

$manifest = @("$ServerDir/steamapps/appmanifest_258550.acf", "$ServerDir/../../appmanifest_258550.acf") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
$build = if ($manifest) { (Select-String -Path $manifest -Pattern '"buildid"\s+"(\d+)"').Matches[0].Groups[1].Value } else { '?' }

$head = [IO.File]::ReadAllBytes($Map)[0..3]
$version = [BitConverter]::ToUInt32([byte[]]$head, 0)
Write-Host "map     $Map ($([math]::Round((Get-Item $Map).Length / 1MB, 1)) MB, container version $version)"
Write-Host "server  $ServerDir (build $build)"
# WorldSetup.InitCoroutine rejects any other version as "World File Outdated".
if ($version -ne 10) { Write-Host "FAIL: container version $version, the server wants 10" -ForegroundColor Red; exit 1 }

$managed = Join-Path $ServerDir 'RustDedicated_Data/Managed'
$mods = Get-ChildItem $managed -Filter '*.dll' | Where-Object { $_.Name -match '^(Oxide\.|Carbon)' }
if ($mods) { Blocked "not a stock server: $($mods.Name -join ', ') in Managed" }

$running = Get-Process RustDedicated -ErrorAction SilentlyContinue
if ($running) { Blocked "RustDedicated already running (pid $($running.Id -join ', ')); one server at a time" }
$free = (Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory / 1MB
if ($free -lt $MinFreeCommitGB) { Blocked ("free commit {0:N1} GB < {1} GB (commit leak? see memory commit-leak-needs-reboot)" -f $free, $MinFreeCommitGB) }
Write-Host ("commit  {0:N1} GB free" -f $free)

$stamp = Get-Date -Format 'yyyyMMddHHmmss'
$identity = "mapx-load-$stamp"
$stage = Join-Path ([IO.Path]::GetTempPath()) "mapx-serverload-$stamp"
New-Item -ItemType Directory -Force $stage | Out-Null
$name = "mapxload$stamp.map"
Copy-Item $Map (Join-Path $stage $name)
$log = Join-Path $stage 'server.log'
$url = if ($Transport -eq 'http') { "http://127.0.0.1:$HttpPort/$name" } else { 'file:///' + ((Join-Path $stage $name) -replace '\\', '/') }

$parked = @()
$server = $null
$http = $null
$verdict = 'FAIL'
$reason = ''
$started = Get-Date
try {
    Get-ChildItem (Join-Path $ServerDir 'HarmonyMods') -Filter '*.dll' -ErrorAction SilentlyContinue | ForEach-Object {
        $to = "$($_.FullName).serverload-parked"
        Move-Item $_.FullName $to -Force
        $parked += @{ From = $to; To = $_.FullName }
    }
    if ($parked) { Write-Host "parked  $($parked.Count) HarmonyMods dll(s)" }

    if ($Transport -eq 'http') {
        $http = Start-Process -FilePath 'py' -ArgumentList '-3', '-m', 'http.server', "$HttpPort", '--bind', '127.0.0.1', '--directory', "`"$stage`"" `
            -PassThru -WindowStyle Hidden
    }

    # -ArgumentList joins on spaces without quoting: no value here may contain a space.
    $arguments = @(
        '-batchmode', '-nographics', '-logfile', "`"$log`"",
        '+server.identity', $identity,
        '+server.levelurl', $url,
        '+server.port', "$Port", '+server.queryport', "$($Port + 1)", '+rcon.port', "$($Port + 2)",
        '+server.hostname', 'mapx-serverload', '+server.maxplayers', '1',
        # Both default on in this build and publish to files.facepunch.com (Bootstrap.StartServer).
        '+server.saveinterval', '100000', '+server.autouploadmap', 'false', '+server.autouploadmapimages', 'false'
    )
    Write-Host "level   $url"
    $server = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory $ServerDir -PassThru -WindowStyle Hidden
    $deadline = $started.AddMinutes($TimeoutMinutes)
    $fatal = "World File (Outdated|Mismatch)|Couldn't Download Level|World cache version mismatch|Generating procedural map"
    while ($true) {
        $text = if (Test-Path $log) { Get-Content $log -Raw -ErrorAction SilentlyContinue } else { '' }
        if ($text -match 'Server startup complete') { $verdict = 'PASS'; break }
        if ($text -match $fatal) { $reason = "log: $($Matches[0])"; break }
        if ($server.HasExited) { $reason = "server exited with code $($server.ExitCode) before startup completed"; break }
        if ((Get-Date) -gt $deadline) { $reason = "timed out after $TimeoutMinutes min"; break }
        Start-Sleep -Seconds 5
    }
    if ($verdict -eq 'PASS') {
        if ($text -notmatch [regex]::Escape("Loading custom map from $url")) { $verdict = 'FAIL'; $reason = 'startup completed, but not from our levelurl' }
        $cached = Get-ChildItem (Join-Path $ServerDir "server/$identity") -Filter '*.map' -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $cached) { $verdict = 'FAIL'; $reason = 'no cached .map in the identity folder' }
        elseif ((Get-FileHash $cached.FullName).Hash -ne (Get-FileHash $Map).Hash) { $verdict = 'FAIL'; $reason = "the server's cached map differs from ours" }
        else { $reason = "loaded $($cached.Name) (identical bytes)" }
    }
}
finally {
    if ($server -and -not $server.HasExited) {
        Get-CimInstance Win32_Process -Filter "ParentProcessId=$($server.Id)" -ErrorAction SilentlyContinue |
            ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
    }
    if ($server) { $server.WaitForExit(60000) | Out-Null }
    if ($http -and -not $http.HasExited) { Stop-Process -Id $http.Id -Force -ErrorAction SilentlyContinue }
    foreach ($p in $parked) { Move-Item $p.From $p.To -Force -ErrorAction SilentlyContinue }
    if (Get-Process -Id $server.Id -ErrorAction SilentlyContinue) { Write-Warning "server pid $($server.Id) is STILL RUNNING" }
}

$elapsed = [math]::Round(((Get-Date) - $started).TotalSeconds)
if (Test-Path $log) {
    $lines = Get-Content $log
    $exceptions = ($lines | Select-String -Pattern 'Exception' -SimpleMatch).Count
    $prefab = ($lines | Select-String -Pattern "Couldn't find prefab|prefab.*not found|Invalid prefab").Count
    Write-Host "`nlog tail ($log):" -ForegroundColor DarkGray
    $lines | Where-Object { $_.Trim() } | Select-Object -Last $TailLines | ForEach-Object { Write-Host "  $_" -ForegroundColor DarkGray }
    Write-Host "`nlog: $($lines.Count) lines, $exceptions mention Exception, $prefab prefab lookup failures"
    $uploads = @($lines | Select-String -Pattern 'uploaded to backend' -SimpleMatch)
    $uploads | ForEach-Object { Write-Host "  UPLOADED: $($_.Line)" -ForegroundColor Red }
    if ($uploads) { $verdict = 'FAIL'; $reason = "the server uploaded to Facepunch's backend despite +server.autouploadmap(images) false" }
}
$colour = if ($verdict -eq 'PASS') { 'Green' } else { 'Red' }
Write-Host "$verdict ($elapsed s, build $build): $reason" -ForegroundColor $colour

if (-not $Keep) {
    Remove-Item (Join-Path $ServerDir "server/$identity") -Recurse -Force -ErrorAction SilentlyContinue
    if ($verdict -eq 'PASS') { Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue }
}
exit $(if ($verdict -eq 'PASS') { 0 } else { 1 })
