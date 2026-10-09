<#
.SYNOPSIS
Make the current snapshots/ the baseline that `task decomp:diff` compares against. Run it once the
diff has been read and the specs fixed. See docs/guides/DECOMP-DIFF.md.
#>
[CmdletBinding()]
param()

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')
$snap = Join-Path (Get-DecompRoot) 'snapshots'
$baseline = Get-BaselineDir

if (-not (Test-Path (Join-Path $snap 'BUILD.txt'))) {
    Write-Host "no snapshot at $snap — run: task decomp:snapshot" -ForegroundColor Yellow
    exit 1
}

if (Test-Path $baseline) { Remove-Item $baseline -Recurse -Force }
New-Item -ItemType Directory -Force $baseline | Out-Null
foreach ($part in 'BUILD.txt', 'index', 'src') {
    Copy-Item (Join-Path $snap $part) $baseline -Recurse
}

$label = (Get-Content (Join-Path $baseline 'BUILD.txt') -TotalCount 1) -replace '^label\s+', ''
Write-Host "baseline is now $label  ($baseline)" -ForegroundColor Green
