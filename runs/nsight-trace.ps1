# Nsight GPU Trace of the opening cut, with larp launched as run-larp.ps1 does plus the story input
# script. Needs GPU performance counters open to all users (NVIDIA Control Panel, Developer; registry RmProfilingAdminOnly=0),
# or an elevated shell. Elevated, the launch stalled (larp drew no frame in minutes), so prefer the setting.
# -StartMs: when the trace starts after launch; 0: on F11 pressed in the game window. Under Nsight the driver
# remakes every pipeline (minutes before the title takes input; press A then), so 0 is the usual choice.
# Output in runs\profiles\nsight.
# -ShaderProfiler adds Nsight's real-time shader profiler, which recompiles every pipeline (no driver cache):
# larp then spends minutes making pipelines before its first frame.
# -Exe: the larp.exe to launch (default target\release; its folder needs D3D12\D3D12Core.dll and the DLSS DLLs).
# -AfterS: larp starts the trace itself (LARP_NGFX_TRACE_AFTER_S, larp-gpu ngfxtrace.rs) once the world has drawn this many
# seconds; then -StartMs is unused. The usual choice: the load's length under Nsight is not known ahead.
param([int]$StartMs = 170000, [int]$Frames = 4, [int]$MetricSet = 2, [switch]$ShaderProfiler, [string]$Exe = '', [int]$AfterS = 0)
$ErrorActionPreference = 'Stop'
Get-Process larp, ngfx -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep 2
$r = Split-Path $PSScriptRoot -Parent
$out = Join-Path $r 'runs\profiles\nsight'
New-Item -ItemType Directory -Force $out | Out-Null
$x = 'C:\Program Files\NVIDIA Corporation\Nsight Graphics 2026.4.1\host\windows-desktop-nomad-x64\ngfx.exe'
$la = Join-Path $env:LOCALAPPDATA 'larp'
$envs = "LARP_GAME_DIR=C:\thetitle\the.titile.Xbox.v1.0.2.1; LARP_SHADER_REPLACE=$r\target\shader-replace; " +
  "LARP_RESOLUTION=2560x1440; LARP_FRAME_RATE=60; LARP_UPSCALER=dlss; LARP_UPSCALER_SCALE=0.667; LARP_SHARPENING=0.2; " +
  "LARP_REFLEX=on; LARP_FSR_PATH=$r\target\release\fsr; LARP_FRAME_GENERATION=off; LARP_CONTROL=$la\control.txt; " +
  "LARP_CAPTURE=$la\captures; LARP_CAPTURE_ASKED=1; LARP_SETTINGS_UNPIN=1; LARP_CRUMBS=1; LARP_UMD_EINVAL=1; " +
  "LARP_UMD_WATCH=1; LARP_INPUT_SCRIPT=$r\runs\start-story.input; LARP_PIPELINES_LISTED=0;" + $(if ($AfterS -gt 0) { " LARP_NGFX_TRACE_AFTER_S=$AfterS;" } else { '' })
$a = @('--activity', 'GPU Trace Profiler', '--exe', $(if ($Exe) { $Exe } else { "$r\target\release\larp.exe" }), '--dir', $r,
  '--args', 'run C:\thetitle\the.titile.Xbox.v1.0.2.1\game_scarlett_master.exe --execute', '--env', $envs,
  '--output-dir', $out) + $(if ($AfterS -gt 0) { @('--start-with-ngfx-sdk') } elseif ($StartMs -gt 0) { @('--start-after-ms', "$StartMs") } else { @('--start-after-hotkey') }) + @('--limit-to-frames', "$Frames", '--max-duration-ms', '2000',
  '--architecture', 'Ampere GA10x', '--metric-set-id', "$MetricSet", '--set-gpu-clocks', 'unaltered', '--auto-export', '--no-timeout')
if ($ShaderProfiler) { $a += '--real-time-shader-profiler' }
# Through Start-Process with file redirects: run with `& $x @a *> file` larp stalled after its first line.
$q = $a | ForEach-Object { if ($_ -match '[\s;]') { '"' + $_ + '"' } else { $_ } }
$p = Start-Process -FilePath $x -ArgumentList $q -RedirectStandardOutput (Join-Path $out 'ngfx-run.txt') -RedirectStandardError (Join-Path $out 'ngfx-run-err.txt') -PassThru -Wait -WindowStyle Hidden
"exit $($p.ExitCode)" | Add-Content (Join-Path $out 'ngfx-run.txt')
