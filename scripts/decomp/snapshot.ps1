<#
.SYNOPSIS
Decompile the server assemblies and refresh snapshots/ — full sources for the worldgen closure,
a signature index for everything else. See docs/guides/DECOMP-DIFF.md.
#>
[CmdletBinding()]
param(
    [string]$ManagedDir,
    [string]$Label,
    [int]$Depth = -1,
    [string]$From,
    [switch]$AllowVersionDrift,
    [switch]$KeepTemp
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')

$cfg = Get-DecompConfig
$repo = Get-DecompRoot
$managed = Resolve-ManagedDir $ManagedDir
$ilspy = Assert-IlspyPin $cfg.ilspycmdVersion -AllowVersionDrift:$AllowVersionDrift
if ($Depth -lt 0) { $Depth = $cfg.closureDepth }

$snapDir = Join-Path $repo 'snapshots'
$srcDir = Join-Path $snapDir 'src'
$idxDir = Join-Path $snapDir 'index'

if ($From) {
    $decomp = (Resolve-Path $From).Path
    Write-Host "reusing decompile at $decomp" -ForegroundColor DarkGray
}
else {
    $decomp = Join-Path ([IO.Path]::GetTempPath()) ("mapx-decomp-" + [Guid]::NewGuid().ToString('n').Substring(0, 8))
    Write-Host "decompiling $($cfg.assemblies.Count) assemblies from $managed ..." -ForegroundColor DarkGray
    Invoke-Decompile -ManagedDir $managed -Assemblies $cfg.assemblies -OutDir $decomp | Out-Null
}

$inv = Get-TypeInventory -DecompDir $decomp -ExcludeFilePatterns $cfg.excludeFilePatterns
Write-Host "inventory: $($inv.Count) types across $($cfg.assemblies.Count) assemblies"

# ---- roots -------------------------------------------------------------------------------------
$stageRoots = Get-StageRoots (Join-Path $repo 'docs/spec/STAGE-GRAPH.md')
$roots = [Collections.Generic.HashSet[string]]::new([string[]]$stageRoots)
foreach ($r in $cfg.extraRoots) { [void]$roots.Add($r) }

$missing = @($roots | Where-Object { -not $inv.ContainsKey($_) } | Sort-Object)
$present = @($roots | Where-Object { $inv.ContainsKey($_) })
Write-Host "roots: $($present.Count) resolved ($($stageRoots.Count) stage classes from docs/spec/STAGE-GRAPH.md + $($cfg.extraRoots.Count) configured)"
if ($missing) {
    # A stage class that stops resolving is itself the headline finding of a monthly run.
    Write-Host "ROOTS NOT IN THIS BUILD ($($missing.Count)): $($missing -join ', ')" -ForegroundColor Yellow
}

# ---- closure -----------------------------------------------------------------------------------
$exclude = [Collections.Generic.HashSet[string]]::new([string[]]$cfg.excludeTypes)
$included = [Collections.Generic.HashSet[string]]::new()
foreach ($t in $present) { [void]$included.Add($t) }
$frontier = @($present)

for ($d = 1; $d -le $Depth; $d++) {
    $next = [Collections.Generic.HashSet[string]]::new()
    foreach ($t in $frontier) {
        $text = Get-Content $inv[$t].FullPath -Raw
        foreach ($m in [regex]::Matches($text, '[A-Za-z_][A-Za-z0-9_]{2,}')) {
            $tok = $m.Value
            if ($inv.ContainsKey($tok) -and -not $included.Contains($tok) -and -not $exclude.Contains($tok)) {
                [void]$next.Add($tok)
            }
        }
    }
    foreach ($t in $next) { [void]$included.Add($t) }
    Write-Host "closure depth $d : +$($next.Count) types (total $($included.Count))"
    if ($next.Count -eq 0) { break }
    $frontier = @($next)
}

# ---- write src ---------------------------------------------------------------------------------
if (Test-Path $srcDir) { Remove-Item $srcDir -Recurse -Force }
foreach ($t in ($included | Sort-Object)) {
    $e = $inv[$t]
    $dest = Join-Path (Join-Path $srcDir $e.Assembly) $e.RelPath
    New-Item -ItemType Directory -Force (Split-Path -Parent $dest) | Out-Null
    # LF and no BOM so the committed snapshot is stable regardless of who runs it.
    $text = (Get-Content $e.FullPath -Raw) -replace "`r`n", "`n"
    [IO.File]::WriteAllText($dest, $text, [Text.UTF8Encoding]::new($false))
}

# ---- write index -------------------------------------------------------------------------------
# Declaration lines only, one per line, each prefixed with its file so every diff line is
# self-describing. Statements never start with an access modifier, which is what makes this hold.
$declRe = '^(?<indent>\t*)(?<decl>(?:public|protected|internal|private|static|abstract|sealed|virtual|override|readonly|const|extern|unsafe|partial|new|async|volatile|explicit|implicit|delegate|event|fixed|namespace)\b.*)$'

if (Test-Path $idxDir) { Remove-Item $idxDir -Recurse -Force }
New-Item -ItemType Directory -Force $idxDir | Out-Null

foreach ($asmDir in (Get-ChildItem $decomp -Directory | Sort-Object Name)) {
    $out = [Collections.Generic.List[string]]::new()
    $files = Get-ChildItem $asmDir.FullName -Recurse -Filter '*.cs' |
        ForEach-Object { [pscustomobject]@{ Rel = $_.FullName.Substring($asmDir.FullName.Length + 1).Replace('\', '/'); Full = $_.FullName } } |
        Where-Object { -not (Test-ExcludedFile $_.Rel $cfg.excludeFilePatterns) } |
        Sort-Object Rel
    foreach ($f in $files) {
        foreach ($line in [IO.File]::ReadAllLines($f.Full)) {
            $m = [regex]::Match($line, $declRe)
            if ($m.Success) { $out.Add("$($f.Rel)`t$($m.Groups['indent'].Value)$($m.Groups['decl'].Value.TrimEnd())") }
        }
    }
    $path = Join-Path $idxDir "$($asmDir.Name).idx"
    [IO.File]::WriteAllText($path, ($out -join "`n") + "`n", [Text.UTF8Encoding]::new($false))
    Write-Host ("index: {0,-20} {1,6} declarations, {2} files" -f $asmDir.Name, $out.Count, $files.Count)
}

# ---- build stamp -------------------------------------------------------------------------------
$stamp = Get-BuildStamp -ManagedDir $managed -Assemblies $cfg.assemblies -IlspyVersion $ilspy -Label $Label
$stamp += @('', "closure depth    $Depth", "closure types    $($included.Count)")
if ($missing) { $stamp += "roots missing    $($missing -join ', ')" }
[IO.File]::WriteAllText((Join-Path $snapDir 'BUILD.txt'), ($stamp -join "`n") + "`n", [Text.UTF8Encoding]::new($false))

if (-not $From -and -not $KeepTemp) { Remove-Item $decomp -Recurse -Force }
elseif ($KeepTemp) { Write-Host "decompile kept at $decomp" -ForegroundColor DarkGray }

Write-Host "`nsnapshot written to $snapDir" -ForegroundColor Green
Write-Host "next: task decomp:diff   (then commit snapshots/ on its own)" -ForegroundColor DarkGray
