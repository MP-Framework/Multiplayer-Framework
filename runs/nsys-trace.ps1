# Nsight Systems GPU metrics of the opening cut: PCIe RX/TX bytes, BAR1 read and write requests (CPU access to card
# memory), SM, DRAM and copy-engine use, sampled at -Hz from launch for -Seconds, with larp launched as run-larp.ps1
# does plus the story input script (the story starts ~65-75 s after launch). No shader instrumentation, so the driver's
# pipeline cache stays in use. Needs GPU counters open to all users.
#
# Run it from a terminal tab (a real console): from a shell with no console nsys hung. nsys returns larp's exit code:
# `--trace=dx12` made larp crash (0xC0000005), as did `nsys launch` and `profile --delay`, so this is GPU metrics only,
# from launch. Output: runs\profiles\nsys\<Name>.nsys-rep and .sqlite (GPU_METRICS by metricId; names in
# TARGET_INFO_GPU_METRICS).
param([int]$Seconds = 140, [int]$Hz = 2000, [string]$Name = 'cut', [string]$Exe = '', [int]$CardBudget = 0, [switch]$FedCopied)
$ErrorActionPreference = 'Stop'
Get-Process larp -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep 2
$r = Split-Path $PSScriptRoot -Parent
$out = Join-Path $r 'runs\profiles\nsys'
New-Item -ItemType Directory -Force $out | Out-Null
$nsys = 'C:\Program Files\NVIDIA Corporation\Nsight Systems 2026.6.1\target-windows-x64\nsys.exe'
$la = Join-Path $env:LOCALAPPDATA 'larp'
$env:LARP_GAME_DIR = 'C:\thetitle\the.titile.Xbox.v1.0.2.1'
$env:LARP_SHADER_REPLACE = Join-Path $r 'target\shader-replace'
$env:LARP_RESOLUTION = '2560x1440'; $env:LARP_FRAME_RATE = '60'; $env:LARP_UPSCALER = 'dlss'
$env:LARP_UPSCALER_SCALE = '0.667'; $env:LARP_SHARPENING = '0.2'; $env:LARP_REFLEX = 'on'
$env:LARP_FSR_PATH = Join-Path $r 'target\release\fsr'; $env:LARP_FRAME_GENERATION = 'off'
$env:LARP_CONTROL = Join-Path $la 'control.txt'; $env:LARP_CAPTURE = Join-Path $la 'captures'; $env:LARP_CAPTURE_ASKED = '1'
$env:LARP_SETTINGS_UNPIN = '1'; $env:LARP_CRUMBS = '1'
$env:LARP_INPUT_SCRIPT = Join-Path $r 'runs\start-story.input'
$env:LARP_FED_MAPPED = if ($FedCopied) { '0' } else { '1' }
$exePath = if ($Exe) { $Exe } else { Join-Path $r 'target\release\larp.exe' }
$larpArgs = @('run', 'C:\thetitle\the.titile.Xbox.v1.0.2.1\game_scarlett_master.exe', '--execute')
if ($CardBudget -gt 0) { $larpArgs += @('--card-budget', "$CardBudget") }
$a = @('profile', '--trace=none', '--sample=none', '--cpuctxsw=none', '--gpu-metrics-devices=0', '--gpu-metrics-set=ga10x',
  "--gpu-metrics-frequency=$Hz", "--duration=$Seconds", '--kill=true', '--force-overwrite=true', '--export=sqlite',
  '--output', (Join-Path $out $Name), $exePath) + $larpArgs
Write-Host "nsys $($a -join ' ')"
& $nsys @a
"$Name exit $LASTEXITCODE" | Add-Content (Join-Path $out 'nsys-run.txt')
