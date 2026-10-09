<#
.SYNOPSIS
Which compiler owns each call site of a method — Burst (f32 throughout) or Mono (double, rounding
only at a store to a float). A method called from both has two correct transcriptions.
See docs/guides/PORTING-A-STAGE.md "Transcribe, do not reimplement" and docs/guides/BIT-EXACT-METHOD.md.

.EXAMPLE
task decomp:regime -- BitUtility.Float2Short
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)][string]$Query,
    [string]$ManagedDir,
    [switch]$Refresh,
    [int]$Max = 40,
    [switch]$AllowVersionDrift
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')

if (-not $Query) { throw 'usage: decomp:regime -- [<Type>.]<Method>' }
$cfg = Get-DecompConfig
$repo = Get-DecompRoot

$type, $method = if ($Query -match '^(.+)\.([^.]+)$') { $Matches[1], $Matches[2] } else { $null, $Query }

# ---- cache -------------------------------------------------------------------------------------
# Bodies outside the worldgen closure are not committed, and a caller search has to see all of them,
# so this keeps a full decompile keyed on the assembly hash. Gitignored; rebuilt when the build moves.
$managed = Resolve-ManagedDir $ManagedDir
$stamp = (Get-FileHash (Join-Path $managed 'Assembly-CSharp.dll') -Algorithm SHA256).Hash.Substring(0, 12).ToLower()
$cache = Join-Path $repo ".decomp-cache/$stamp"

if ($Refresh -and (Test-Path $cache)) { Remove-Item $cache -Recurse -Force }
if (-not (Test-Path $cache)) {
    Assert-IlspyPin $cfg.ilspycmdVersion -AllowVersionDrift:$AllowVersionDrift | Out-Null
    Write-Host "building decompile cache for build $stamp (one-off, ~30 s) ..." -ForegroundColor DarkGray
    Invoke-Decompile -ManagedDir $managed -Assemblies $cfg.assemblies -OutDir $cache | Out-Null
}

# ---- scan --------------------------------------------------------------------------------------
$declRe = '^(?<indent>\t*)(?<decl>(?:public|protected|internal|private|static|abstract|sealed|virtual|override|readonly|const|extern|unsafe|partial|new|async|volatile|explicit|implicit|delegate|event|fixed)\b.*)$'
$typeRe = '\b(class|struct|interface|enum)\b'
$callRe = [regex]"(?<![\w.])(?:\w+\s*\.\s*)?$([regex]::Escape($method))\s*\("

# A [BurstCompile] on the type covers every method in it; on a method, only that method.
function Get-BurstTag {
    param([string[]]$Lines, [int]$DeclLine)
    for ($i = $DeclLine - 1; $i -ge 0 -and $i -ge $DeclLine - 6; $i--) {
        $t = $Lines[$i].Trim()
        if ($t -eq '' -or $t.StartsWith('//')) { continue }
        if ($t -notmatch '^\[') { break }
        if ($t -match 'BurstCompile') {
            if ($t -match 'FloatMode\s*=\s*FloatMode\.(\w+)') { return "FloatMode.$($Matches[1])" }
            return 'BurstCompile'
        }
    }
    $null
}

$sites = [Collections.Generic.List[object]]::new()
$definedIn = [Collections.Generic.List[string]]::new()

foreach ($asmDir in Get-ChildItem $cache -Directory) {
    foreach ($f in Get-ChildItem $asmDir.FullName -Recurse -Filter '*.cs') {
        $text = [IO.File]::ReadAllText($f.FullName)
        if (-not $callRe.IsMatch($text)) { continue }

        $lines = [IO.File]::ReadAllLines($f.FullName)
        $curType = $null; $curTypeBurst = $null; $curMethod = $null; $curMethodBurst = $null
        for ($i = 0; $i -lt $lines.Count; $i++) {
            $m = [regex]::Match($lines[$i], $declRe)
            if ($m.Success) {
                $decl = $m.Groups['decl'].Value.TrimEnd()
                if ($decl -match $typeRe) {
                    $curType = $decl; $curTypeBurst = Get-BurstTag $lines $i
                    $curMethod = $null; $curMethodBurst = $null
                }
                elseif ($decl -match '\(') {
                    $curMethod = $decl; $curMethodBurst = Get-BurstTag $lines $i
                }
                # The definition itself is not a call site.
                if ($decl -match "\b$([regex]::Escape($method))\s*\(") {
                    $definedIn.Add("$($asmDir.Name)/$([IO.Path]::GetFileNameWithoutExtension($f.Name))  $decl")
                    continue
                }
            }
            if (-not $callRe.IsMatch($lines[$i])) { continue }
            if ($lines[$i].Trim().StartsWith('//')) { continue }

            $burst = if ($curMethodBurst) { $curMethodBurst } elseif ($curTypeBurst) { $curTypeBurst } else { $null }
            $sites.Add([pscustomobject]@{
                    Assembly = $asmDir.Name
                    File     = [IO.Path]::GetFileNameWithoutExtension($f.Name)
                    Type     = $curType
                    Method   = $curMethod
                    Regime   = if ($burst) { 'BURST' } else { 'Mono' }
                    Detail   = $burst
                    Line     = $i + 1
                    Code     = $lines[$i].Trim()
                })
        }
    }
}

# ---- report ------------------------------------------------------------------------------------
Write-Host ''
if ($definedIn.Count -gt 0) {
    Write-Host 'defined in:' -ForegroundColor Cyan
    $definedIn | Select-Object -Unique | ForEach-Object { Write-Host "  $_" }
}

# @() matters: a single group is a scalar whose .Count is the group's size, which reads as
# "11 regimes" and fires the two-transcriptions warning on a single-regime method.
$grouped = @($sites | Group-Object Regime)
Write-Host "`ncall sites of $($method)(): $($sites.Count)" -ForegroundColor Cyan
if ($sites.Count -eq 0) {
    Write-Host '  none found — check the name, or the callee may be reached through an interface' -ForegroundColor Yellow
    return
}

foreach ($g in ($grouped | Sort-Object Name -Descending)) {
    $colour = if ($g.Name -eq 'BURST') { 'Magenta' } else { 'Green' }
    Write-Host "`n  == $($g.Name) ($($g.Count)) ==" -ForegroundColor $colour
    foreach ($s in ($g.Group | Select-Object -First $Max)) {
        $fn = if ($s.Method -and $s.Method -match '\b(\w+)\s*\(') { $Matches[1] } else { '<field/init>' }
        $owner = $s.File + '.' + $fn
        Write-Host ('    {0,-52} {1}:{2}' -f $owner, $s.File, $s.Line) -ForegroundColor DarkGray
        if ($s.Detail -and $s.Detail -ne 'BurstCompile') { Write-Host "        $($s.Detail)" -ForegroundColor DarkMagenta }
    }
    if ($g.Count -gt $Max) { Write-Host "    ... and $($g.Count - $Max) more (-Max to raise)" -ForegroundColor DarkGray }
}

if ($grouped.Count -gt 1) {
    Write-Host "`n$($grouped.Count) regimes — this method has two correct transcriptions." -ForegroundColor Yellow
    Write-Host 'Match where the C# STORES, not just what it computes (docs/guides/PORTING-A-STAGE.md).' -ForegroundColor Yellow
}
else {
    Write-Host "`nsingle regime: $($grouped[0].Name)" -ForegroundColor DarkGray
}
Write-Host 'Receiver types are not resolved — same-named methods on other types can appear above.' -ForegroundColor DarkGray

# The nastier hazard is not a Burst *caller* but a Burst *re-implementation*: GenerateErosionSplat
# never calls SetSplat, it dispatches PaintSplatJob which rewrites the same logic in f32. Call-site
# search cannot see that, so name the jobs and let the reader compare them by hand.
if ($type) {
    $typeFile = Get-ChildItem $cache -Recurse -Filter "$type.cs" | Select-Object -First 1
    if ($typeFile) {
        $body = [IO.File]::ReadAllText($typeFile.FullName)
        # Uppercase only: the local `paintSplatJob` resolves to PaintSplatJob.cs on a case-insensitive
        # filesystem and would list every job twice.
        $jobs = [regex]::Matches($body, '\b([A-Z]\w*Job)\b') | ForEach-Object { $_.Groups[1].Value } | Select-Object -Unique
        $found = [Collections.Generic.List[string]]::new()
        foreach ($j in $jobs) {
            $jf = Get-ChildItem $cache -Recurse -Filter "$j.cs" | Select-Object -First 1
            if (-not $jf) { continue }
            $jl = [IO.File]::ReadAllLines($jf.FullName)
            $tagged = $jl | Where-Object { $_ -match 'BurstCompile' } | Select-Object -First 1
            $tag = if ($tagged) { ($tagged.Trim() -replace '^\[|\]$', '') } else { 'no BurstCompile' }
            $found.Add(('    {0,-44} {1}' -f $j, $tag))
        }
        if ($found.Count -gt 0) {
            Write-Host "`njobs referenced by ${type}:" -ForegroundColor Cyan
            $found | ForEach-Object { Write-Host $_ -ForegroundColor DarkGray }
            Write-Host '    A Burst job here may RE-IMPLEMENT the logic rather than call it — compare bodies.' -ForegroundColor Yellow
        }
    }
}
