<#
.SYNOPSIS
Check the verbatim ILSpy bodies quoted in the spec docs against the shipped build.
Tagged blocks look like:  <!-- spec: Assembly-CSharp/PlaceMonuments#Process -->  above the fence.
Exit code 1 if any tagged quote no longer appears in its type. See docs/guides/DECOMP-DIFF.md.
#>
[CmdletBinding()]
param(
    [string]$ManagedDir,
    [string]$From,
    [switch]$AllowVersionDrift
)

. (Join-Path (Split-Path -Parent $PSCommandPath) 'common.ps1')

$cfg = Get-DecompConfig
$repo = Get-DecompRoot

# Always decompiles fresh unless handed a dir: reading snapshots/src instead would compare the specs
# against the *previous* build and report everything healthy on the one run that matters.
if ($From) {
    $decomp = (Resolve-Path $From).Path
}
else {
    $managed = Resolve-ManagedDir $ManagedDir
    Assert-IlspyPin $cfg.ilspycmdVersion -AllowVersionDrift:$AllowVersionDrift | Out-Null
    $decomp = Join-Path ([IO.Path]::GetTempPath()) ("mapx-rot-" + [Guid]::NewGuid().ToString('n').Substring(0, 8))
    Write-Host "decompiling for spec check ..." -ForegroundColor DarkGray
    Invoke-Decompile -ManagedDir $managed -Assemblies $cfg.assemblies -OutDir $decomp | Out-Null
}

function Get-TaggedBlocks {
    param([string]$Path)
    # Rust doc comments carry the same tag and fence as the markdown docs; stripping `//!`/`///` lets
    # a transcription live next to the port that reads it instead of only in a spec doc. Only doc
    # comments are stripped, so a `// ```` in ordinary code cannot open a phantom fence.
    $lines = Get-Content $Path | ForEach-Object { $_ -replace '^\s*//[/!]\s?', '' }
    $blocks = [Collections.Generic.List[object]]::new()
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -notmatch $SpecTagRe) { continue }
        $asm = $Matches[1]; $type = $Matches[2]; $member = $Matches[3]; $hash = $Matches[4]
        if ($hash) {
            $blocks.Add([pscustomobject]@{ Line = $i + 1; Assembly = $asm; Type = $type; Member = $member; Body = $null; Hash = $hash })
            continue
        }
        $j = $i + 1
        while ($j -lt $lines.Count -and $lines[$j].Trim() -eq '') { $j++ }
        if ($j -ge $lines.Count -or $lines[$j] -notmatch '^```') {
            $blocks.Add([pscustomobject]@{ Line = $i + 1; Assembly = $asm; Type = $type; Member = $member; Body = $null; Hash = $null })
            continue
        }
        $body = [Collections.Generic.List[string]]::new()
        for ($k = $j + 1; $k -lt $lines.Count -and $lines[$k] -notmatch '^```'; $k++) { $body.Add($lines[$k]) }
        $blocks.Add([pscustomobject]@{ Line = $i + 1; Assembly = $asm; Type = $type; Member = $member; Body = ($body -join "`n"); Hash = $null })
    }
    $blocks
}

$typeCache = @{}
function Get-TypeText {
    param([string]$Assembly, [string]$Type)
    $key = "$Assembly/$Type"
    if (-not $typeCache.ContainsKey($key)) {
        $hit = Find-TypeFile $decomp $Assembly $Type
        $typeCache[$key] = if ($hit) { Get-Content $hit.FullName -Raw } else { $null }
    }
    $typeCache[$key]
}

# A glob entry sweeps for tags rather than naming files, so a newly ported stage that transcribes a
# body is checked the month it lands instead of the month someone remembers to list it. Globbed files
# with no tag are silently skipped; a named one that has none is reported, because that is a doc that
# was expected to carry quotes.
function Resolve-SpecDocs {
    param([string[]]$Patterns, [string]$Repo)
    foreach ($p in $Patterns) {
        if ($p -notmatch '[*?]') { [pscustomobject]@{ Doc = $p; Globbed = $false }; continue }
        # PowerShell wildcards have no globstar — `a/**/*.rs` matches exactly one directory level, so
        # it would silently skip both the top level and anything nested twice. Split and recurse.
        $files = if ($p -match '^(.*?)/?\*\*/(.+)$') {
            Get-ChildItem (Join-Path $Repo $Matches[1]) -Recurse -File -Filter $Matches[2] -ErrorAction SilentlyContinue
        }
        else {
            Get-ChildItem (Join-Path $Repo $p) -File -ErrorAction SilentlyContinue
        }
        foreach ($f in $files) {
            [pscustomobject]@{ Doc = $f.FullName.Substring($Repo.Length).TrimStart('\', '/').Replace('\', '/'); Globbed = $true }
        }
    }
}

$stale = 0; $ok = 0; $broken = 0; $checked = 0; $renamed = 0
foreach ($entry in (Resolve-SpecDocs $cfg.specDocs $repo)) {
    $doc = $entry.Doc
    $path = Join-Path $repo $doc
    if (-not (Test-Path $path)) { Write-Host "SKIP $doc (not found)" -ForegroundColor Yellow; continue }
    # @(): the returned list unrolls on output, so a file with one tagged block arrives as a bare
    # object and `.Count` throws under StrictMode. Only ever hit once .rs files joined the sweep.
    $blocks = @(Get-TaggedBlocks $path)
    if ($blocks.Count -eq 0 -and $entry.Globbed) { continue }
    Write-Host "`n$doc  ($($blocks.Count) tagged)" -ForegroundColor Cyan
    if ($blocks.Count -eq 0) {
        Write-Host '  no tagged quotes — run task decomp:tag to propose tags' -ForegroundColor DarkGray
        continue
    }
    foreach ($b in $blocks) {
        $checked++
        $name = if ($b.Member) { "$($b.Type)#$($b.Member)" } else { $b.Type }
        if (-not $b.Body -and -not $b.Hash) {
            Write-Host ('  {0,-46} BROKEN TAG (no fence follows, line {1})' -f $name, $b.Line) -ForegroundColor Red
            $broken++; continue
        }
        $text = Get-TypeText $b.Assembly $b.Type
        if (-not $text) {
            Write-Host ('  {0,-46} TYPE GONE from {1}' -f $name, $b.Assembly) -ForegroundColor Red
            $stale++; continue
        }
        if ($b.Hash) {
            $members = if ($b.Member) { $b.Member -split ',' } else { @() }
            $now = Get-MemberHash $text $members
            if ($now -eq $b.Hash) {
                Write-Host ('  {0,-46} ok (hash)' -f $name) -ForegroundColor DarkGray
                $ok++
            }
            else {
                $what = if ($now) { "body changed, now $now" } else { 'member gone' }
                Write-Host ('  {0,-46} STALE (line {1}): {2}' -f $name, $b.Line, $what) -ForegroundColor Red
                $stale++
            }
            continue
        }
        $r = Test-QuoteChunks -Body $b.Body -TypeSource (Get-NormalizedCode $text)
        if ($r.Ok -and $r.Kind -eq 'Renamed') {
            Write-Host ('  {0,-46} ok (decompiler local renumbering only)' -f $name) -ForegroundColor DarkGray
            $renamed++; $ok++
        }
        elseif ($r.Ok) {
            Write-Host ('  {0,-46} ok' -f $name) -ForegroundColor DarkGray
            $ok++
        }
        else {
            Write-Host ('  {0,-46} STALE (line {1})' -f $name, $b.Line) -ForegroundColor Red
            Write-Host ("       gone: $($r.Missing)") -ForegroundColor DarkYellow
            $stale++
        }
    }
}

if (-not $From) { Remove-Item $decomp -Recurse -Force }

Write-Host "`n$checked tagged quotes: $ok ok ($renamed via renumbering only), $stale stale, $broken broken tags"
if ($stale -gt 0) {
    Write-Host 'A stale quote means the spec no longer describes the build — re-read the type before' -ForegroundColor Yellow
    Write-Host 'trusting any ported stage that cites it.' -ForegroundColor Yellow
    exit 1
}
