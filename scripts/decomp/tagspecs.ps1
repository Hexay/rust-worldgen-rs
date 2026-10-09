<#
.SYNOPSIS
Bootstrap for the spec-rot check: find untagged C# fences in the spec docs, locate which decompiled
type each fragment came from, and propose (or with -Apply, insert) the spec tag above the fence.
Blocks that match nothing are usually hand-written or superseded quotes — leave those untagged.
#>
[CmdletBinding()]
param(
    [string]$ManagedDir,
    [string]$From,
    [switch]$Apply,
    [switch]$AllowVersionDrift
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')

$cfg = Get-DecompConfig
$repo = Get-DecompRoot

if ($From) {
    $decomp = (Resolve-Path $From).Path
}
else {
    $managed = Resolve-ManagedDir $ManagedDir
    Assert-IlspyPin $cfg.ilspycmdVersion -AllowVersionDrift:$AllowVersionDrift | Out-Null
    $decomp = Join-Path ([IO.Path]::GetTempPath()) ("mapx-tag-" + [Guid]::NewGuid().ToString('n').Substring(0, 8))
    Write-Host 'decompiling ...' -ForegroundColor DarkGray
    Invoke-Decompile -ManagedDir $managed -Assemblies $cfg.assemblies -OutDir $decomp | Out-Null
}

# One normalized copy of every type, held once and reused across all fragments.
Write-Host 'normalizing decompiled sources ...' -ForegroundColor DarkGray
$corpus = [Collections.Generic.List[object]]::new()
foreach ($asmDir in Get-ChildItem $decomp -Directory) {
    foreach ($f in Get-ChildItem $asmDir.FullName -Recurse -Filter '*.cs') {
        $rel = $f.FullName.Substring($asmDir.FullName.Length + 1).Replace('\', '/')
        if (Test-ExcludedFile $rel $cfg.excludeFilePatterns) { continue }
        $corpus.Add([pscustomobject]@{
                Assembly = $asmDir.Name
                Type     = [IO.Path]::GetFileNameWithoutExtension($f.Name)
                Text     = Get-NormalizedCode (Get-Content $f.FullName -Raw)
            })
    }
}
Write-Host "corpus: $($corpus.Count) types"

$proposed = 0; $ambiguous = 0; $unmatched = 0
foreach ($doc in $cfg.specDocs) {
    $path = Join-Path $repo $doc
    if (-not (Test-Path $path)) { continue }
    $lines = [Collections.Generic.List[string]](Get-Content $path)

    # Collect first, edit after: inserting tags shifts every later line number.
    $edits = [Collections.Generic.List[object]]::new()
    Write-Host "`n$doc" -ForegroundColor Cyan
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -notmatch '^```csharp\s*$') { continue }
        $close = $i + 1
        while ($close -lt $lines.Count -and $lines[$close] -notmatch '^```') { $close++ }
        $body = ($lines[($i + 1)..($close - 1)] -join "`n")
        $prev = if ($i -gt 0) { $lines[$i - 1] } else { '' }
        if ($prev -match '<!--\s*spec:') { $i = $close; continue }

        $hits = @($corpus | Where-Object { (Test-QuoteChunks -Body $body -TypeSource $_.Text).Ok })
        $label = "line $($i + 1)"

        # A quote that is ALREADY stale matches nothing exactly. Without this fallback those blocks
        # would stay untagged and be excluded from the rot check forever — the ones that most need it.
        $fuzzy = $false
        if ($hits.Count -eq 0) {
            $probes = @($body -split "`n" | ForEach-Object { Get-NormalizedCode $_ } | Where-Object { $_.Length -gt 20 })
            if ($probes.Count -ge 2) {
                $best = $corpus | ForEach-Object {
                    $t = $_
                    $n = @($probes | Where-Object { $t.Text.Contains($_) }).Count
                    [pscustomobject]@{ Type = $t; Score = $n / $probes.Count }
                } | Sort-Object Score -Descending | Select-Object -First 1
                if ($best.Score -ge 0.3) { $hits = @($best.Type); $fuzzy = $true }
            }
        }

        if ($hits.Count -eq 1 -and $fuzzy) {
            $tag = "<!-- spec: $($hits[0].Assembly)/$($hits[0].Type) -->"
            Write-Host ('  {0,-12} -> {1}   ALREADY STALE — tag it, then read the type' -f $label, $tag) -ForegroundColor Yellow
            $edits.Add([pscustomobject]@{ At = $i; Tag = $tag })
            $proposed++
        }
        elseif ($hits.Count -eq 1) {
            $tag = "<!-- spec: $($hits[0].Assembly)/$($hits[0].Type) -->"
            Write-Host ('  {0,-12} -> {1}' -f $label, $tag) -ForegroundColor Green
            $edits.Add([pscustomobject]@{ At = $i; Tag = $tag })
            $proposed++
        }
        elseif ($hits.Count -gt 1) {
            Write-Host ('  {0,-12} AMBIGUOUS: {1}' -f $label, (($hits | ForEach-Object { "$($_.Assembly)/$($_.Type)" }) -join ', ')) -ForegroundColor Yellow
            $ambiguous++
        }
        else {
            Write-Host ('  {0,-12} no match — hand-written or superseded, leave untagged' -f $label) -ForegroundColor DarkGray
            $unmatched++
        }
        $i = $close
    }

    if ($Apply -and $edits.Count -gt 0) {
        foreach ($e in ($edits | Sort-Object At -Descending)) { $lines.Insert($e.At, $e.Tag) }
        [IO.File]::WriteAllLines($path, $lines)
        Write-Host "  applied $($edits.Count) tags" -ForegroundColor Green
    }
}

if (-not $From) { Remove-Item $decomp -Recurse -Force }

Write-Host "`n$proposed unique, $ambiguous ambiguous, $unmatched unmatched"
if (-not $Apply -and $proposed -gt 0) { Write-Host 're-run with -Apply to insert the unique ones' -ForegroundColor DarkGray }
