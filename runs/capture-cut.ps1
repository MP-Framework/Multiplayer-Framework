# Captures a Tracy trace of the opening cutscene's cut: waits for larp to start, then
# connects tracy-capture at -After seconds for -Seconds seconds (the cut is ~210 s after launch
# with runs\start-story.input). Writes runs\profiles\cut-<time>.tracy.
param([int]$After = 180, [int]$Seconds = 80)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$capture = Join-Path $repo 'tools\tracy-0.14.1\tracy-capture.exe'
$out = Join-Path $repo ("runs\profiles\cut-{0}.tracy" -f (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force (Split-Path $out) | Out-Null
$began = Get-Date
while (-not (Get-Process larp -ErrorAction SilentlyContinue)) {
  if (((Get-Date) - $began).TotalSeconds -gt 120) { throw 'larp did not start' }
  Start-Sleep -Milliseconds 500
}
$started = (Get-Process larp).StartTime
$wait = $After - ((Get-Date) - $started).TotalSeconds
if ($wait -gt 0) { Start-Sleep -Seconds $wait }
"capturing from {0:HH:mm:ss} for {1} s into {2}" -f (Get-Date).ToUniversalTime(), $Seconds, (Split-Path $out -Leaf)
& $capture -o $out -a 127.0.0.1 -s $Seconds -f
"capture ended {0:HH:mm:ss}" -f (Get-Date).ToUniversalTime()
Get-Item $out | Select-Object Name, Length
