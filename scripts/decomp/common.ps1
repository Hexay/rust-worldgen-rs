# Shared helpers for the decompile snapshot / diff / spec-rot tools. See docs/guides/DECOMP-DIFF.md.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:DecompDir = Split-Path -Parent $PSCommandPath
$script:RepoRoot = Split-Path -Parent (Split-Path -Parent $script:DecompDir)

function Get-DecompRoot { $script:RepoRoot }
function Get-BaselineDir { Join-Path $script:RepoRoot 'snapshots-baseline' }
function Get-DecompConfig { Get-Content (Join-Path $script:DecompDir 'config.json') -Raw | ConvertFrom-Json }

function Resolve-ManagedDir {
    param([string]$ManagedDir)
    if (-not $ManagedDir) { $ManagedDir = $env:RUST_MANAGED_DIR }
    if (-not $ManagedDir) { throw 'no managed dir: pass -ManagedDir, or run via Taskfile which sets RUST_MANAGED_DIR' }
    if (-not (Test-Path $ManagedDir)) { throw "managed dir not found: $ManagedDir" }
    (Resolve-Path $ManagedDir).Path.Replace('\', '/')
}

function Get-IlspyVersion {
    $line = (& ilspycmd --version 2>&1) | Where-Object { $_ -match '^ilspycmd:\s*(\S+)' } | Select-Object -First 1
    if (-not $line) { throw 'ilspycmd not on PATH — see docs/history/docs.md for the pinned install (9.0.0.7889)' }
    $Matches[1]
}

# A decompiler upgrade rewrites every body and manufactures a whole-assembly fake diff, so the pin is
# enforced rather than documented.
function Assert-IlspyPin {
    param([string]$Expected, [switch]$AllowVersionDrift)
    $actual = Get-IlspyVersion
    if ($actual -ne $Expected) {
        $msg = "ilspycmd is $actual but snapshots are pinned to $Expected. Every body would re-diff. " +
               "Install the pin (docs/history/docs.md) or re-run with -AllowVersionDrift and record the change in BUILD.txt."
        if (-not $AllowVersionDrift) { throw $msg }
        Write-Host "WARNING: $msg" -ForegroundColor Yellow
    }
    $actual
}

function Get-BuildStamp {
    param([string]$ManagedDir, [string[]]$Assemblies, [string]$IlspyVersion, [string]$Label)

    # <steamapps>/common/<server>/RustDedicated_Data/Managed -> <steamapps>/appmanifest_258550.acf.
    # Walks off the drive root for a non-steamcmd install (the older rustserver one), which is not an error —
    # that build just has no Steam manifest to stamp.
    # A `+force_install_dir` install keeps its manifest in <install>/steamapps instead.
    $install = Split-Path -Parent (Split-Path -Parent $ManagedDir)
    $steamApps = $ManagedDir
    for ($i = 0; $i -lt 4 -and $steamApps; $i++) { $steamApps = Split-Path -Parent $steamApps }
    $acf = @(
        $(if ($install) { Join-Path $install 'steamapps/appmanifest_258550.acf' })
        $(if ($steamApps) { Join-Path $steamApps 'appmanifest_258550.acf' })
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    $buildId = 'unknown'; $updated = 'unknown'
    if ($acf -and (Test-Path $acf)) {
        $text = Get-Content $acf -Raw
        if ($text -match '"buildid"\s+"(\d+)"') { $buildId = $Matches[1] }
        if ($text -match '"LastUpdated"\s+"(\d+)"') {
            $updated = [DateTimeOffset]::FromUnixTimeSeconds([long]$Matches[1]).UtcDateTime.ToString('yyyy-MM-dd HH:mm:ss') + ' UTC'
        }
    }

    $lines = @(
        "label            $(if ($Label) { $Label } else { '(none)' })"
        "steam buildid    $buildId"
        "steam updated    $updated"
        "managed dir      $ManagedDir"
        "ilspycmd         $IlspyVersion"
        ''
        'assembly                       size        sha256'
    )
    foreach ($a in $Assemblies) {
        $p = Join-Path $ManagedDir $a
        $h = (Get-FileHash $p -Algorithm SHA256).Hash.ToLower()
        $lines += ('{0,-30} {1,-11} {2}' -f $a, (Get-Item $p).Length, $h)
    }
    $lines
}

function Invoke-Decompile {
    param([string]$ManagedDir, [string[]]$Assemblies, [string]$OutDir)
    foreach ($a in $Assemblies) {
        $name = [IO.Path]::GetFileNameWithoutExtension($a)
        $dest = Join-Path $OutDir $name
        & ilspycmd (Join-Path $ManagedDir $a) -o $dest -p --disable-updatecheck | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "ilspycmd failed on $a" }
    }
    $OutDir
}

function Test-ExcludedFile {
    param([string]$RelPath, [string[]]$Patterns)
    foreach ($pat in $Patterns) { if ($RelPath -like "*$pat") { return $true } }
    $false
}

# One .cs per top-level type, so the basename is the type name.
function Get-TypeInventory {
    param([string]$DecompDir, [string[]]$ExcludeFilePatterns)
    # Ordinal: a default hashtable matches case-insensitively, so the local `prefab` would resolve to
    # the type `Prefab` and drag half the assembly into the closure on identifiers that reference nothing.
    $inv = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    foreach ($asmDir in Get-ChildItem $DecompDir -Directory) {
        foreach ($f in Get-ChildItem $asmDir.FullName -Recurse -Filter '*.cs') {
            $rel = $f.FullName.Substring($asmDir.FullName.Length + 1).Replace('\', '/')
            if (Test-ExcludedFile $rel $ExcludeFilePatterns) { continue }
            $type = [IO.Path]::GetFileNameWithoutExtension($f.Name)
            if (-not $inv.ContainsKey($type)) {
                $inv[$type] = [pscustomobject]@{ Assembly = $asmDir.Name; RelPath = $rel; FullPath = $f.FullName }
            }
        }
    }
    $inv
}

function Get-StageRoots {
    param([string]$StageGraphPath)
    $roots = [Collections.Generic.HashSet[string]]::new()
    foreach ($line in Get-Content $StageGraphPath) {
        if ($line -match '^\|\s*\d+\s*\|\s*([A-Za-z0-9_]+)\s*\|') { [void]$roots.Add($Matches[1]) }
    }
    if ($roots.Count -eq 0) { throw "no stage classes parsed from $StageGraphPath — the table shape changed" }
    $roots
}

# Whitespace-insensitive so a quoted fragment survives re-indentation, but token-exact so operand
# order and association — which docs/spec/PLACEMENT-SPEC.md calls the spec — still have to match.
function Get-NormalizedCode {
    param([string]$Text)
    ($Text -replace '\s+', ' ').Trim()
}

# The docs stitch several methods into one fence, in reading order rather than source order, so a
# whole-block match is guaranteed to fail on those. Each blank-line-separated chunk must appear
# verbatim; their order and what sits between them is the doc's business.
function Split-QuoteChunks {
    param([string]$Body)
    $Body -split "(\r?\n){2,}" |
        ForEach-Object { Get-NormalizedCode $_ } |
        Where-Object { $_.Length -ge 20 -and $_ -notmatch '^[./\s]+$' }
}

# ILSpy numbers its generated locals by position, so inserting one statement renumbers every later
# local (num4 -> num11) with nothing semantic behind it. Collapsing only the digits keeps distinct
# prefixes distinct, so this cannot hide a swap between differently-named locals.
function Get-RenumberInsensitive {
    param([string]$Text)
    [regex]::Replace($Text, '\b([A-Za-z_][A-Za-z0-9_]*?)\d+\b', '$1#')
}

$script:SpecTagRe = '^\s*<!--\s*spec:\s*([^/\s]+)/([A-Za-z0-9_.]+?)(?:#(\S+))?(?:\s+@\s*([0-9a-f]{12}))?\s*-->\s*$'

# One .cs per top-level type; nested types live in their parent's file.
function Find-TypeFile {
    param([string]$DecompDir, [string]$Assembly, [string]$Type)
    $asmDir = Join-Path $DecompDir $Assembly
    if (-not (Test-Path $asmDir)) { return $null }
    Get-ChildItem $asmDir -Recurse -Filter "$Type.cs" | Select-Object -First 1
}

# Every declaration named $Name in a decompiled type, overloads included, each with its body. ILSpy
# closes a block at its opener's indentation, so a body ends at the first line that is exactly that
# indentation plus `}`. Statements never start with a modifier, so a call site cannot match.
function Get-MemberSource {
    param([string]$TypeText, [string]$Name)
    $lines = $TypeText -split "\r?\n"
    $n = [regex]::Escape($Name)
    $declRe = "^(\t*)(?:public|protected|internal|private|static|abstract|sealed|virtual|override|readonly|const|extern|unsafe|partial|new|async)\b.*(?:\b$n\s*[(<]|\b(?:class|struct|enum|interface)\s+$n\b|\s$n\s*(?:[=;{]|$))"
    $out = [Collections.Generic.List[string]]::new()
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $m = [regex]::Match($lines[$i], $declRe)
        if (-not $m.Success) { continue }
        $indent = $m.Groups[1].Value
        $out.Add($lines[$i])
        if ($i + 1 -lt $lines.Count -and $lines[$i + 1] -ceq "$indent{") {
            for ($i++; $i -lt $lines.Count; $i++) {
                $out.Add($lines[$i])
                if ($lines[$i] -ceq "$indent}") { break }
            }
        }
    }
    $out -join "`n"
}

# Exact modulo whitespace, with no renumbering tolerance: a member's locals only renumber when that
# member's own body changed, which is the thing to report. Null when a named member is absent.
function Get-MemberHash {
    param([string]$TypeText, [string[]]$Members)
    $source = if ($Members) {
        $parts = foreach ($m in $Members) {
            $s = Get-MemberSource $TypeText $m
            if (-not $s) { return $null }
            $s
        }
        $parts -join "`n"
    }
    else { $TypeText }
    $bytes = [Text.Encoding]::UTF8.GetBytes((Get-NormalizedCode $source))
    ([BitConverter]::ToString([Security.Cryptography.SHA256]::HashData($bytes)) -replace '-', '').Substring(0, 12).ToLowerInvariant()
}

# Ok       — verbatim.
# Renamed  — matches once decompiler local numbering is collapsed; cosmetic, caused by the build.
# Stale    — the code itself moved, OR the doc paraphrased a body it declares verbatim. Both need a human.
function Test-QuoteChunks {
    param([string]$Body, [string]$TypeSource)
    $loose = $null
    $kind = 'Ok'
    foreach ($chunk in (Split-QuoteChunks $Body)) {
        if ($TypeSource.Contains($chunk)) { continue }
        if ($null -eq $loose) { $loose = Get-RenumberInsensitive $TypeSource }
        if ($loose.Contains((Get-RenumberInsensitive $chunk))) { $kind = 'Renamed'; continue }
        $head = if ($chunk.Length -gt 64) { $chunk.Substring(0, 64) + '...' } else { $chunk }
        return [pscustomobject]@{ Ok = $false; Kind = 'Stale'; Missing = $head }
    }
    [pscustomobject]@{ Ok = $true; Kind = $kind; Missing = $null }
}
