<#
.SYNOPSIS
Present the snapshot diff against the accepted baseline: index-level changes first (new/removed/
re-signatured members anywhere in the assemblies), then body-level changes inside the worldgen
closure. See docs/guides/DECOMP-DIFF.md.
#>
[CmdletBinding()]
param(
    [string]$Baseline,
    [int]$MaxLines = 60
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')
$repo = Get-DecompRoot
$snap = Join-Path $repo 'snapshots'
if (-not $Baseline) { $Baseline = Get-BaselineDir }

function Show-Capped {
    param([string[]]$Lines, [string]$More)
    $Lines | Select-Object -First $MaxLines | ForEach-Object { Write-Host "  $_" }
    if ($Lines.Count -gt $MaxLines) {
        Write-Host "  ... and $($Lines.Count - $MaxLines) more — $More" -ForegroundColor DarkGray
    }
}

function Get-SnapshotDiff {
    param([string]$Part, [string[]]$Options)
    # --no-index exits 1 on any difference, so its exit code carries nothing here.
    & git -c core.autocrlf=false diff --no-index @Options -- (Join-Path $Baseline $Part) (Join-Path $snap $Part)
}

if (-not (Test-Path (Join-Path $snap 'BUILD.txt'))) {
    Write-Host "no snapshot at $snap — run: task decomp:snapshot" -ForegroundColor Yellow
    exit 0
}
# A missing baseline produces an empty diff, which reads as "nothing changed" — the one wrong answer.
if (-not (Test-Path (Join-Path $Baseline 'BUILD.txt'))) {
    Write-Host "no accepted baseline at $Baseline — nothing to diff against." -ForegroundColor Yellow
    Write-Host 'establish it first:  task decomp:accept' -ForegroundColor DarkGray
    exit 0
}

$build = Get-SnapshotDiff 'BUILD.txt'
if ($build) {
    Write-Host "`n== BUILD ==" -ForegroundColor Cyan
    $build | Where-Object { $_ -match '^[-+](?!\+\+|--)' } | ForEach-Object { Write-Host "  $_" }
}

$idxMore = "git diff --no-index $Baseline/index snapshots/index"
$idx = Get-SnapshotDiff 'index' '-U0'
$added = @($idx | Where-Object { $_ -match '^\+(?!\+\+)' } | ForEach-Object { $_.Substring(1) })
$removed = @($idx | Where-Object { $_ -match '^-(?!--)' } | ForEach-Object { $_.Substring(1) })

Write-Host "`n== INDEX  (whole assemblies, signatures only) ==" -ForegroundColor Cyan
if (-not $added -and -not $removed) {
    Write-Host '  no declaration changed' -ForegroundColor DarkGray
}
else {
    # New/removed *types* are the headline: a stage class appearing here that the port has never seen
    # is exactly the case a closure-scoped diff cannot show.
    $typeRe = '\t(?:public|internal|private|protected|static|abstract|sealed|partial|new|unsafe|readonly)[\w\s]*\b(?:class|struct|interface|enum|delegate)\b'
    $newTypes = @($added | Where-Object { $_ -match $typeRe })
    $goneTypes = @($removed | Where-Object { $_ -match $typeRe })
    if ($newTypes) { Write-Host "  -- types added ($($newTypes.Count)) --" -ForegroundColor Green; Show-Capped $newTypes $idxMore }
    if ($goneTypes) { Write-Host "  -- types removed ($($goneTypes.Count)) --" -ForegroundColor Red; Show-Capped $goneTypes $idxMore }

    $memAdd = @($added | Where-Object { $_ -notmatch $typeRe })
    $memGone = @($removed | Where-Object { $_ -notmatch $typeRe })
    Write-Host "  -- members: +$($memAdd.Count) / -$($memGone.Count) --" -ForegroundColor DarkGray
    $members = @($memAdd | ForEach-Object { "+ $_" }) + @($memGone | ForEach-Object { "- $_" })
    Show-Capped $members $idxMore
}

Write-Host "`n== BODIES  (worldgen closure) ==" -ForegroundColor Cyan
$stat = @(Get-SnapshotDiff 'src' '--stat')
if (-not $stat) { Write-Host '  no body changed' -ForegroundColor DarkGray }
else { $stat | ForEach-Object { Write-Host "  $_" } }

Write-Host "`n== NOT COVERED ==" -ForegroundColor Cyan
Write-Host '  Base layers (height/biome/splat/topology) are native — no managed diff can see them.' -ForegroundColor DarkGray
Write-Host '  Types outside the closure appear at signature level only, never as bodies.' -ForegroundColor DarkGray
Write-Host "`nnext: task decomp:rot   (are our spec docs still true of this build?), then task decomp:accept" -ForegroundColor DarkGray
exit 0
