<#
.SYNOPSIS
Proves a custom-settings capture applied what it was asked to: the WorldConfig readback in
world.json, and a hit for every override rule. Called by probe-run.ps1; exit code = problems found.
See docs/guides/CUSTOM-CAPTURES.md.
#>
param(
    [Parameter(Mandatory)][string]$Trace,
    [string]$WorldConfig,
    [string]$Overrides
)

$ErrorActionPreference = 'Stop'
$problems = 0
function Fail([string]$msg) { Write-Host "  $msg" -ForegroundColor Red; $script:problems++ }

$worldPath = Join-Path $Trace 'world.json'
if (-not (Test-Path $worldPath)) { Fail 'no world.json — nothing to audit'; exit 1 }
$world = Get-Content $worldPath -Raw | ConvertFrom-Json

Write-Host "`ncustom settings:" -ForegroundColor Cyan
if (-not $world.custom) { Fail 'world.json custom is not true — the probe saw no config and no overrides' }

if ($WorldConfig) {
    $want = Get-Content $WorldConfig -Raw
    if (-not $world.configFile) { Fail 'world.configfile convar was empty in-game' }
    # The game keeps the raw text it parsed; an empty JsonString means the load failed and was only logged.
    if ($world.config.JsonString -ne $want) { Fail "config.JsonString differs from $WorldConfig — the file did not load" }
    else { Write-Host "  worldconfig applied ($($world.configFile))" -ForegroundColor Green }
    $world.config.PSObject.Properties | Where-Object Name -ne 'JsonString' |
        ForEach-Object { Write-Host ("    {0,-26} {1}" -f $_.Name, ($_.Value -join ',')) -ForegroundColor DarkGray }
}

if ($Overrides) {
    $appliedPath = Join-Path $Trace 'overrides-applied.json'
    if (-not (Test-Path $appliedPath)) { Fail 'no overrides-applied.json — the overrides patch did not install (see server log "overrides")' }
    else {
        $applied = Get-Content $appliedPath -Raw | ConvertFrom-Json
        foreach ($r in $applied.rules) {
            if ($r.hits -lt 1) { Fail "$($r.section)[$($r.rule)] never applied — its type/where/path matched nothing" }
        }
        foreach ($e in @($applied.applied | Where-Object { $_.PSObject.Properties.Name -contains 'error' })) {
            Fail "$($e.section)[$($e.rule)] error: $($e.error)"
        }
        $applied.applied | Where-Object { $_.PSObject.Properties.Name -notcontains 'error' } | ForEach-Object {
            $at = if ($_.order -ne $null) { "@$($_.order)" } else { "$($_.path) ($($_.copy))" }
            Write-Host ("    {0}[{1}] {2}.{3} {4} -> {5}  {6}" -f $_.section, $_.rule, $_.type, $_.member, $_.old, $_.new, $at) -ForegroundColor DarkGray
        }
        if ($problems -eq 0) { Write-Host "  $(@($applied.rules).Count) override rule(s) applied" -ForegroundColor Green }
    }
}
exit $problems
