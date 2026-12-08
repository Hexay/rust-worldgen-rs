<#
.SYNOPSIS
Present the snapshot diff: index-level changes first (new/removed/re-signatured members anywhere in
the assemblies), then body-level changes inside the worldgen closure. See docs/guides/DECOMP-DIFF.md.
#>
[CmdletBinding()]
param(
    [string]$Rev = 'HEAD',
    [int]$MaxLines = 60
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')
$repo = Get-DecompRoot

function Show-Capped {
    param([string[]]$Lines, [string]$More)
    $Lines | Select-Object -First $MaxLines | ForEach-Object { Write-Host "  $_" }
    if ($Lines.Count -gt $MaxLines) {
        Write-Host "  ... and $($Lines.Count - $MaxLines) more — $More" -ForegroundColor DarkGray
    }
}

# Untracked snapshots produce an empty diff, which reads as "nothing changed" — the one wrong answer.
$tracked = & git -C $repo ls-tree -r --name-only $Rev -- 'snapshots'
if (-not $tracked) {
    Write-Host "no committed snapshot at $Rev — nothing to diff against." -ForegroundColor Yellow
    Write-Host "establish the baseline first:  git -C $repo add snapshots && git -C $repo commit -m 'snapshot: <build>'" -ForegroundColor DarkGray
    exit 0
}

$build = & git -C $repo diff $Rev -- 'snapshots/BUILD.txt'
if ($build) {
    Write-Host "`n== BUILD ==" -ForegroundColor Cyan
    $build | Where-Object { $_ -match '^[-+](?!\+\+|--)' } | ForEach-Object { Write-Host "  $_" }
}

$idx = & git -C $repo diff -U0 $Rev -- 'snapshots/index'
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
    if ($newTypes) { Write-Host "  -- types added ($($newTypes.Count)) --" -ForegroundColor Green; Show-Capped $newTypes "git diff $Rev -- snapshots/index" }
    if ($goneTypes) { Write-Host "  -- types removed ($($goneTypes.Count)) --" -ForegroundColor Red; Show-Capped $goneTypes "git diff $Rev -- snapshots/index" }

    $memAdd = @($added | Where-Object { $_ -notmatch $typeRe })
    $memGone = @($removed | Where-Object { $_ -notmatch $typeRe })
    Write-Host "  -- members: +$($memAdd.Count) / -$($memGone.Count) --" -ForegroundColor DarkGray
    $members = @($memAdd | ForEach-Object { "+ $_" }) + @($memGone | ForEach-Object { "- $_" })
    Show-Capped $members "git diff $Rev -- snapshots/index"
}

Write-Host "`n== BODIES  (worldgen closure) ==" -ForegroundColor Cyan
$stat = @(& git -C $repo diff --stat $Rev -- 'snapshots/src')
if (-not $stat) { Write-Host '  no body changed' -ForegroundColor DarkGray }
else { $stat | ForEach-Object { Write-Host "  $_" } }

Write-Host "`n== NOT COVERED ==" -ForegroundColor Cyan
Write-Host '  Base layers (height/biome/splat/topology) are native — no managed diff can see them.' -ForegroundColor DarkGray
Write-Host '  Types outside the closure appear at signature level only, never as bodies.' -ForegroundColor DarkGray
Write-Host "`nnext: task decomp:rot   (are our spec docs still true of this build?)" -ForegroundColor DarkGray
