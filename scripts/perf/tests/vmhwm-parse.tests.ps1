# Exercises the exact parse mem.ps1 uses for /proc/<pid>/status, against a real-shaped sample.
# The Test-Path//proc branch cannot run on Windows; this covers the part that can actually be wrong.
$sample = @'
Name:	worldgen
State:	R (running)
VmPeak:	 4293184 kB
VmSize:	 2118392 kB
VmLck:	       0 kB
VmHWM:	  953472 kB
VmRSS:	  950112 kB
VmData:	 1993216 kB
'@
$path = Join-Path ([IO.Path]::GetTempPath()) 'vmhwm-sample.txt'
Set-Content -Path $path -Value $sample

$line = (Get-Content $path) -match '^VmHWM:'
if (-not $line) { throw 'VmHWM line not matched' }
if ($line[0] -notmatch '(\d+)\s*kB') { throw "kB not parsed from: $($line[0])" }
$bytes = [int64]$Matches[1] * 1024

Write-Host ("matched line : {0}" -f $line[0].Trim())
Write-Host ("bytes        : {0}" -f $bytes)
Write-Host ("MB           : {0}" -f [Math]::Round($bytes / 1MB, 1))

if ($bytes -ne 976355328) { throw "expected 976355328 bytes, got $bytes" }
# Must pick VmHWM, never VmPeak — VmPeak here is 4.3 GB of reservation against 931 MB touched.
if ([Math]::Round($bytes / 1MB, 1) -ne 931.1) { throw 'wrong MB' }
Write-Host 'OK — VmHWM parsed, VmPeak correctly ignored' -ForegroundColor Green
Remove-Item $path -Force
