# The opening cut with the diagnostics build (target\modbuild\diag\larp.exe, built with
# `cargo build --profile diag -p larp --features larp/diagnostics --target-dir target\modbuild`) and the barrier
# statistics logged (larp-gpu barriers.rs `stats`, debug level): title barriers per frame and the layer's own waits
# by site. Settings as run-larp.ps1 plus the story input script. Log: %LOCALAPPDATA%\larp\logs\run-<time>.log.
param([string]$LogFilter = 'info,larp_gpu::barriers=debug', [int]$CardBudget = 0, [string]$InputScript = 'start-story-diag.input', [string]$ExePath = '', [string]$Reflex = 'on')
$r = Split-Path $PSScriptRoot -Parent
$exe = if ($ExePath) { $ExePath } else { Join-Path $r 'target\modbuild\diag\larp.exe' }
$la = Join-Path $env:LOCALAPPDATA 'larp'
$env:LARP_GAME_DIR = 'C:\thetitle\the.titile.Xbox.v1.0.2.1'
$env:LARP_SHADER_REPLACE = Join-Path $r 'target\shader-replace'
$env:LARP_RESOLUTION = '2560x1440'; $env:LARP_FRAME_RATE = '60'; $env:LARP_UPSCALER = 'dlss'
$env:LARP_UPSCALER_SCALE = '0.667'; $env:LARP_SHARPENING = '0.2'; $env:LARP_REFLEX = $Reflex
$env:LARP_FSR_PATH = Join-Path $r 'target\release\fsr'; $env:LARP_FRAME_GENERATION = 'off'
$env:LARP_CONTROL = Join-Path $la 'control.txt'; $env:LARP_CAPTURE = Join-Path $la 'captures'; $env:LARP_CAPTURE_ASKED = '1'
$env:LARP_SETTINGS_UNPIN = '1'; $env:LARP_CRUMBS = '1'
$env:LARP_INPUT_SCRIPT = Join-Path $r (Join-Path 'runs' $InputScript)
$env:LARP_LOG = $LogFilter
Remove-Item env:LARP_FED_MAPPED -ErrorAction SilentlyContinue
$larpArgs = @('run', 'C:\thetitle\the.titile.Xbox.v1.0.2.1\game_scarlett_master.exe', '--execute')
if ($CardBudget -gt 0) { $larpArgs += @('--card-budget', "$CardBudget") }
$ErrorActionPreference = 'Continue'
$dir = Join-Path $la 'logs'
New-Item -ItemType Directory -Force $dir | Out-Null
$file = Join-Path $dir ("run-{0:yyyyMMdd-HHmmss}.log" -f (Get-Date))
Write-Host "logging to $file"
$quoted = ($larpArgs | ForEach-Object { '"' + $_ + '"' }) -join ' '
cmd /c "`"$exe`" $quoted > `"$file`" 2>&1"
