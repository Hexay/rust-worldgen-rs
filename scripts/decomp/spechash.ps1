<#
.SYNOPSIS
Print the hash a spec tag pins a decompiled member to:  spechash.ps1 Assembly-CSharp/PlaceMonuments#Process,CheckPlacement
Reads the local snapshots/src unless handed another decompile. -Show prints the hashed source too.
See docs/guides/DECOMP-DIFF.md "Spec tags".
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Tag,
    [string]$From,
    [switch]$Show
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')

if ("<!-- spec: $Tag -->" -notmatch $SpecTagRe) { throw "not a spec tag: $Tag  (want <Assembly>/<Type>[#Member,Member])" }
$asm = $Matches[1]; $type = $Matches[2]
$members = if ($Matches[3]) { $Matches[3] -split ',' } else { @() }

if (-not $From) { $From = Join-Path (Get-DecompRoot) 'snapshots/src' }
$file = Find-TypeFile $From $asm $type
if (-not $file) { throw "$asm/$type not found under $From" }
$text = Get-Content $file.FullName -Raw

$hash = Get-MemberHash $text $members
if (-not $hash) {
    $gone = $members | Where-Object { -not (Get-MemberSource $text $_) }
    throw "no declaration named $($gone -join ', ') in $asm/$type"
}
if ($Show) {
    foreach ($m in $members) { Write-Host (Get-MemberSource $text $m) -ForegroundColor DarkGray }
}
Write-Output "<!-- spec: $Tag @ $hash -->"
