<#
.SYNOPSIS
Is a class's body the same in the installed build as in the committed snapshot? Per type SAME /
RENUMBERED / CHANGED / NOBASE / GONE, and per custom-generator setting when run without types.
See docs/guides/CUSTOM-CAPTURES.md.

.EXAMPLE
task decomp:gate -- WorldConfig GenerateRiverLayout
task decomp:gate -- -Markdown ../claude_docs/research/x/custom-oracle-gate.md
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0, ValueFromRemainingArguments)][string[]]$Types,
    [string]$Rev = 'HEAD',
    [string]$ManagedDir,
    [string]$Settings,
    [string]$Markdown,
    # Every type in the committed closure; prints only the ones that are not SAME. The control run.
    [switch]$All,
    [switch]$AllowVersionDrift
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')
# git show's bytes are UTF-8; the console default would mangle non-ASCII and fake a CHANGED.
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

$cfg = Get-DecompConfig
$repo = Get-DecompRoot
$managed = Resolve-ManagedDir $ManagedDir
$cache = Get-DecompCache -ManagedDir $managed -AllowVersionDrift:$AllowVersionDrift
$inv = Get-TypeInventory -DecompDir $cache -ExcludeFilePatterns $cfg.excludeFilePatterns

$baseBuild = (& git -C $repo show "${Rev}:snapshots/BUILD.txt") -join "`n"
$baseId = if ($baseBuild -match 'steam buildid\s+(\S+)') { $Matches[1] } else { 'unknown' }
$liveId = (Get-BuildStamp -ManagedDir $managed -Assemblies @() -IlspyVersion '' -Label '')[1] -replace '^steam buildid\s+', ''
$baseFiles = @{}
foreach ($p in (& git -C $repo ls-tree -r --name-only $Rev -- 'snapshots/src')) {
    $baseFiles[[IO.Path]::GetFileNameWithoutExtension($p)] = $p
}
$baseIndex = @{}
foreach ($a in $cfg.assemblies) {
    $name = [IO.Path]::GetFileNameWithoutExtension($a)
    $baseIndex[$name] = @(& git -C $repo show "${Rev}:snapshots/index/$name.idx")
}

function Get-Verdict {
    param([string]$Type)
    $live = if ($inv.ContainsKey($Type)) { $inv[$Type] } else { $null }
    # Basenames collide across namespaces (two Spline.cs); pin the live file to the snapshot's path.
    if ($baseFiles.ContainsKey($Type) -and $baseFiles[$Type] -match '^snapshots/src/([^/]+)/(.+)$') {
        $pinned = Join-Path $cache "$($Matches[1])/$($Matches[2])"
        if (Test-Path $pinned) { $live = [pscustomobject]@{ Assembly = $Matches[1]; RelPath = $Matches[2]; FullPath = $pinned } }
    }
    if (-not $live) { return [pscustomobject]@{ Type = $Type; Verdict = 'GONE'; Detail = "not in build $liveId" } }
    $liveText = ((Get-Content $live.FullPath -Raw) -replace "`r`n", "`n").TrimEnd()
    if (-not $baseFiles.ContainsKey($Type)) {
        # Outside the committed closure: only declaration lines exist for the base build.
        $prefix = "$($live.RelPath)`t"
        $old = @($baseIndex[$live.Assembly] | Where-Object { $_.StartsWith($prefix) })
        $new = @($liveText -split "`n" | Where-Object { $_ -match '^\t*(?:public|protected|internal|private|static|abstract|sealed|virtual|override|readonly|const|extern|unsafe|partial|new|async|volatile|explicit|implicit|delegate|event|fixed|namespace)\b' } |
            ForEach-Object { $prefix + $_.TrimEnd() })
        $sig = if (($old -join "`n") -eq ($new -join "`n")) { 'signatures same' } else { 'SIGNATURES DIFFER' }
        return [pscustomobject]@{ Type = $Type; Verdict = 'NOBASE'; Detail = "body not in snapshot; $sig" }
    }
    $baseText = ((& git -C $repo show "${Rev}:$($baseFiles[$Type])") -join "`n").TrimEnd()
    if ($baseText -eq $liveText) { return [pscustomobject]@{ Type = $Type; Verdict = 'SAME'; Detail = '' } }
    # Burst trampolines embed a per-compile index (DECOMP-DIFF.md gotchas); the AOT body is native and unseen.
    $tramp = '_[0-9A-F]{8}_0024'
    if (($baseText -replace $tramp, '_N_0024') -eq ($liveText -replace $tramp, '_N_0024')) {
        return [pscustomobject]@{ Type = $Type; Verdict = 'TRAMPOLINE'; Detail = 'Burst trampoline index only; native body not compared' }
    }
    if ((Get-RenumberInsensitive $baseText) -eq (Get-RenumberInsensitive $liveText)) {
        return [pscustomobject]@{ Type = $Type; Verdict = 'RENUMBERED'; Detail = 'identifier digits only — read the diff' }
    }
    $a = [Collections.Generic.HashSet[string]]::new([string[]]($baseText -split "`n"))
    $b = [Collections.Generic.HashSet[string]]::new([string[]]($liveText -split "`n"))
    $gone = @($baseText -split "`n" | Where-Object { -not $b.Contains($_) }).Count
    $added = @($liveText -split "`n" | Where-Object { -not $a.Contains($_) }).Count
    [pscustomobject]@{ Type = $Type; Verdict = 'CHANGED'; Detail = "-$gone +$added lines" }
}

Write-Host "gate: snapshot $Rev (build $baseId) vs $managed (build $liveId)" -ForegroundColor Cyan
if ($baseId -eq $liveId) { Write-Host "  both sides are build $baseId — every verdict is vacuous" -ForegroundColor Yellow }

if ($All) { $Types = @($baseFiles.Keys | Sort-Object) }
if ($Types) {
    $rows = $Types | ForEach-Object { $_ -split ',' } | Where-Object { $_ } | ForEach-Object { Get-Verdict $_.Trim() }
    $rows | Where-Object { -not $All -or $_.Verdict -ne 'SAME' } |
        ForEach-Object { Write-Host ("  {0,-28} {1,-10} {2}" -f $_.Type, $_.Verdict, $_.Detail) }
    $bad = @($rows | Where-Object Verdict -ne 'SAME').Count
    Write-Host "$($rows.Count) type(s), $bad not SAME"
    exit $bad
}

if (-not $Settings) { $Settings = Join-Path (Split-Path -Parent $PSCommandPath) 'gate-settings.json' }
$map = Get-Content $Settings -Raw | ConvertFrom-Json
$verdicts = @{}
$settingRows = foreach ($s in $map.settings) {
    $types = @($s.types)
    foreach ($g in ($s.via -split ',' | Where-Object { $_ })) { $types += @($map.groups.$g) }
    $types = @($types | Select-Object -Unique)
    foreach ($t in $types) { if (-not $verdicts.ContainsKey($t)) { $verdicts[$t] = Get-Verdict $t } }
    $bad = @($types | Where-Object { $verdicts[$_].Verdict -ne 'SAME' })
    [pscustomobject]@{
        Setting = $s.setting; Cls = $s.cls; Types = $types
        Verdict = if ($bad) { 'BLOCKED' } else { 'TRUSTED' }
        Blockers = ($bad | ForEach-Object { "$_ ($($verdicts[$_].Verdict))" }) -join ', '
    }
}

Write-Host "`n== classes ==" -ForegroundColor Cyan
$classRows = $verdicts.Values | Sort-Object Type
$classRows | ForEach-Object { Write-Host ("  {0,-28} {1,-10} {2}" -f $_.Type, $_.Verdict, $_.Detail) }
Write-Host "`n== settings ==" -ForegroundColor Cyan
$settingRows | ForEach-Object {
    $color = if ($_.Verdict -eq 'TRUSTED') { 'Green' } else { 'Red' }
    Write-Host ("  {0,-48} {1} {2,-8} {3}" -f $_.Setting, $_.Cls, $_.Verdict, $_.Blockers) -ForegroundColor $color
}
$counts = $classRows | Group-Object Verdict | ForEach-Object { "$($_.Name) $($_.Count)" }
Write-Host ("`nclasses: {0}; settings: {1} trusted, {2} blocked" -f ($counts -join ', '),
    @($settingRows | Where-Object Verdict -eq 'TRUSTED').Count, @($settingRows | Where-Object Verdict -eq 'BLOCKED').Count)

if ($Markdown) {
    $md = @(
        "| class | verdict | detail |", "|---|---|---|"
        $classRows | ForEach-Object { "| $($_.Type) | $($_.Verdict) | $($_.Detail) |" }
        '', "| setting | cls | verdict | classes | blockers |", "|---|---|---|---|---|"
        $settingRows | ForEach-Object { "| $($_.Setting) | $($_.Cls) | $($_.Verdict) | $($_.Types -join ', ') | $($_.Blockers) |" }
    )
    [IO.File]::WriteAllText($Markdown, (@("<!-- generated by task decomp:gate: snapshot $Rev build $baseId vs build $liveId -->", '') + $md -join "`n") + "`n", [Text.UTF8Encoding]::new($false))
    Write-Host "wrote $Markdown" -ForegroundColor DarkGray
}
exit @($settingRows | Where-Object Verdict -ne 'TRUSTED').Count
