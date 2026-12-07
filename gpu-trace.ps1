<#
  Windows' GPU kernel trace for larp's device removals (tools\larp-gpu.wprp): video memory moves,
  residency and device status, kept in a 1 GB ring in memory. Run from an ADMINISTRATOR PowerShell.

    .\gpu-trace.ps1 -Start    # before starting larp (larp itself runs from any window, as usual)
    .\gpu-trace.ps1 -Stop     # after a crash: saves the ring to %LOCALAPPDATA%\larp\logs\gpu-trace-<time>.etl
    .\gpu-trace.ps1 -Cancel   # stop without saving
#>
param([switch]$Start, [switch]$Stop, [switch]$Cancel)
$ErrorActionPreference = 'Stop'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) { throw 'Kernel tracing needs an administrator PowerShell (right-click PowerShell > Run as administrator).' }
$wprp = Join-Path $PSScriptRoot 'tools\larp-gpu.wprp'
if ($Start) {
  wpr -start "$wprp!LarpGpu"
  if ($LASTEXITCODE -eq 0) { Write-Host 'GPU trace recording (ring in memory). Start larp now; after a crash run .\gpu-trace.ps1 -Stop' }
} elseif ($Stop) {
  $dir = Join-Path $env:LOCALAPPDATA 'larp\logs'
  New-Item -ItemType Directory -Force $dir | Out-Null
  $file = Join-Path $dir ("gpu-trace-{0:yyyyMMdd-HHmmss}.etl" -f (Get-Date))
  wpr -stop $file
  if ($LASTEXITCODE -eq 0) { Write-Host "saved $file" }
} elseif ($Cancel) {
  wpr -cancel
} else {
  wpr -status
}

