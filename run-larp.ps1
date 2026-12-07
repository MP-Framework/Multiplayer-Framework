<#
  Launch profile for this PC: RTX 3080 (10 GB), i7-12700F, 32 GB RAM, 2560x1440 @ 144 Hz.

    .\run-larp.ps1            # start the game
    .\run-larp.ps1 -Check     # load + bind only, do not start (quick sanity check)
    .\run-larp.ps1 -Log       # start the game, writing all output to a log file
    .\run-larp.ps1 -LowVram   # textures one level coarser, if the F9 panel's VRAM row fills up
    .\run-larp.ps1 -FrameGen  # FSR frame generation: one generated frame per real one (60 -> ~120 fps)
    .\run-larp.ps1 -World     # same as -Mods; free roam without the story is the larp_freemode mod in the mods folder
    .\run-larp.ps1 -Hide a.rpf,b.rpf  # the title finds no file by these names (LARP_HIDE_FILES)
    .\run-larp.ps1 -Mods      # load the mod DLLs in %LOCALAPPDATA%\larp\mods (build-larp.ps1 puts the sample there)
    .\run-larp.ps1 -Dred      # GPU crash reports: on a device removal the log names the programs the card was in
                              # and what the faulting address lies in (D3D12 DRED; costs a little GPU time)
    .\run-larp.ps1 -Aftermath # NVIDIA GPU crash dumps (needs a build with --features larp/aftermath): on a device
                              # removal %LOCALAPPDATA%\larp\aftermath gets a .nv-gpudmp for Nsight Graphics
    .\run-larp.ps1 -CardBudget 8192 # cap larp's card memory at 8192 MB (larp aims ~512 MB under it), to leave the
                              # driver and other programs room on the 10 GB card
    .\run-larp.ps1 -MemReport # log the card-memory report (budget, use, shared, MB per pool) every 30 s; needs a build
                              # with --features larp/diagnostics (a plain release build logs info and nothing finer)
    .\run-larp.ps1 -Pinned    # the options set below are fixed for the run (F10 and larp-mcp cannot change them)
    .\run-larp.ps1 -NoCrumbs  # no breadcrumbs: by default each command list writes where the card is in it, which
                              # a device removal's log reports (larp's crumbs.rs; a tiny write per pipeline bound)
    .\run-larp.ps1 -PipelinesApart # test: no pipeline creation runs while lists are handed to the driver (larp's
                              # calls.rs); the run log says every 30 s how long submissions waited for it
    .\run-larp.ps1 -ListsApart     # test: a submission's lists go to the driver one call a list; a call that
                              # takes over 20 ms is logged with its list's place (larp's host.rs execute)
    .\run-larp.ps1 -NoReflex  # test: NVIDIA Reflex's low latency mode off (larp's reflex.rs gives no sleep or markers)
    .\run-larp.ps1 -UmdCatch  # test: when the NVIDIA driver fails a submission, the log says its error and where it was
                              # raised, and %LOCALAPPDATA%\larp\logs gets a minidump (larp's umdcatch.rs)

  In game: F10 = layer settings menu, F9 = performance/VRAM panel.
  The variables set below give their options' starting values; F10 and larp-mcp can still change them for the
  rest of the run (LARP_SETTINGS_UNPIN), unless -Pinned. Remove a line to take the value from the settings file.
#>
param([switch]$Check, [switch]$Log, [switch]$LowVram, [switch]$FrameGen, [switch]$Mods, [switch]$World, [string[]]$Hide = @(), [switch]$Dred, [switch]$Aftermath, [int]$CardBudget = 0, [switch]$MemReport, [switch]$Pinned, [switch]$NoCrumbs, [switch]$PipelinesApart, [switch]$ListsApart, [switch]$NoReflex, [switch]$UmdCatch, [Parameter(ValueFromRemainingArguments)] $TitleArgs)

$ErrorActionPreference = 'Stop'
$repo = $PSScriptRoot
$exe  = Join-Path $repo 'target\release\larp.exe'
$game = 'C:\thetitle\the.titile.Xbox.v1.0.2.1'

if (-not (Test-Path $exe)) { throw "larp.exe not built: run .\build-larp.ps1 first" }
if (-not (Test-Path (Join-Path $repo 'target\release\D3D12\D3D12Core.dll'))) { throw "target\release\D3D12\D3D12Core.dll missing (Agility SDK 1.620.2)" }

# Paths (cache and saves default to %LOCALAPPDATA%\larp\cache and \data, outside the repo as larp requires).
$env:LARP_GAME_DIR = $game
# The build compiles the replacement shaders into target\shader-replace, but larp.exe looks beside itself
# (target\release\shader-replace) or at the repo root: name the folder the build writes.
$env:LARP_SHADER_REPLACE = Join-Path $repo 'target\shader-replace'

# Picture
$env:LARP_RESOLUTION     = '2560x1440'   # your monitor's native size
$env:LARP_FRAME_RATE     = '60'          # the title's cap: 30, 40 or 60
$env:LARP_UPSCALER       = 'dlss'        # nvngx_dlss.dll is beside larp.exe
$env:LARP_UPSCALER_SCALE = '0.667'       # DLSS Quality (0.58 balanced, 0.5 performance)
$env:LARP_SHARPENING     = '0.2'
$env:LARP_REFLEX         = $(if ($NoReflex) { 'off' } else { 'on' })
# AMD's FidelityFX runtime (FSR 3.1 on this card), for FSR frame generation and the FSR upscaler option.
$env:LARP_FSR_PATH = Join-Path $repo 'target\release\fsr'
# Frame generation: DLSS's needs an RTX 40-series or newer, so on the 3080 it is FSR's, on top of DLSS
# upscaling. -FrameGen turns it on (60 fps cap -> ~120 shown); otherwise off.
if ($FrameGen) {
  $env:LARP_FRAME_GENERATION = '2x'
  $env:LARP_FRAME_GENERATOR  = 'fsr'
} else {
  $env:LARP_FRAME_GENERATION = 'off'
}
if ($LowVram) { $env:LARP_TEXTURE_DETAIL = '1' }
# Mods (larp's mods.rs): DLLs exporting larp_mod_main, run on the game thread each frame.
# -World is -Mods: free roam is the larp_freemode mod (target\release\larp_freemode.dll put in the mods folder).
if ($Mods -or $World) { $env:LARP_MODS = Join-Path $env:LOCALAPPDATA 'larp\mods' } else { Remove-Item env:LARP_MODS -ErrorAction SilentlyContinue }
# Files the title must not find (larp-hle files.rs), comma separated names.
if ($Hide) { $env:LARP_HIDE_FILES = $Hide -join ',' } else { Remove-Item env:LARP_HIDE_FILES -ErrorAction SilentlyContinue }
# Device-removed data (larp's host.rs, `LARP_D3D12_DRED`): no shader or pipeline changes, nothing recompiles.
if ($Dred) { $env:LARP_D3D12_DRED = '1' } else { Remove-Item env:LARP_D3D12_DRED -ErrorAction SilentlyContinue }
# NVIDIA Aftermath crash dumps (larp's aftermath.rs): the dump folder, and the SDK's library (version 2.27).
if ($Aftermath) {
  $env:LARP_AFTERMATH = Join-Path $env:LOCALAPPDATA 'larp\aftermath'
  New-Item -ItemType Directory -Force $env:LARP_AFTERMATH | Out-Null
  $env:LARP_AFTERMATH_PATH = 'C:\thetitle\tools\aftermath\lib\x64'
} else {
  Remove-Item env:LARP_AFTERMATH, env:LARP_AFTERMATH_PATH -ErrorAction SilentlyContinue
}

# Card-memory report (larp's hostmem.rs, debug level): every 30 s and when use first passes the budget.
if ($MemReport) { $env:LARP_LOG = 'info,larp_gpu::hostmem=debug' } else { Remove-Item env:LARP_LOG -ErrorAction SilentlyContinue }

# Live control (larp-hle's control.rs, driven by larp-mcp): commands are lines appended to this file, answers go
# to the run log; screenshots asked for that way land in the capture folder. Only builds with control.rs read it.
$env:LARP_CONTROL = Join-Path $env:LOCALAPPDATA 'larp\control.txt'
$env:LARP_CAPTURE = Join-Path $env:LOCALAPPDATA 'larp\captures'
$env:LARP_CAPTURE_ASKED = '1'   # only the frames asked for, not every power-of-two frame
# The variables above start their options; the F10 menu and larp-mcp may change them (larp's settings.rs).
if ($Pinned) { Remove-Item env:LARP_SETTINGS_UNPIN -ErrorAction SilentlyContinue } else { $env:LARP_SETTINGS_UNPIN = '1' }
# Breadcrumbs (larp's crumbs.rs): on a device removal the log says which lists and pipelines were on the card.
if ($NoCrumbs) { Remove-Item env:LARP_CRUMBS -ErrorAction SilentlyContinue } else { $env:LARP_CRUMBS = '1' }
# Pipeline creation kept apart from submissions (larp's calls.rs), a test of the device removals.
if ($PipelinesApart) { $env:LARP_PIPELINES_APART = '1' } else { Remove-Item env:LARP_PIPELINES_APART -ErrorAction SilentlyContinue }
if ($UmdCatch) { $env:LARP_UMD_CATCH = '1' } else { Remove-Item env:LARP_UMD_CATCH -ErrorAction SilentlyContinue }
if ($ListsApart) { $env:LARP_LISTS_APART = '1' } else { Remove-Item env:LARP_LISTS_APART -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Force $env:LARP_CAPTURE | Out-Null

$larpArgs = @('run', (Join-Path $game 'game_scarlett_master.exe'))
if (-not $Check) { $larpArgs += '--execute' }
# A lower card budget (larp's cardmem.rs): the lower of it and the system's holds.
if ($CardBudget -gt 0) { $larpArgs += @('--card-budget', "$CardBudget") }
if ($TitleArgs) { $larpArgs += '--'; $larpArgs += $TitleArgs }

# larp logs to stderr; Windows PowerShell 5.1 would turn that into errors under 'Stop'.
$ErrorActionPreference = 'Continue'
if ($Log) {
  $dir = Join-Path $env:LOCALAPPDATA 'larp\logs'
  New-Item -ItemType Directory -Force $dir | Out-Null
  $file = Join-Path $dir ("run-{0:yyyyMMdd-HHmmss}.log" -f (Get-Date))
  Write-Host "logging to $file"
  $quoted = ($larpArgs | ForEach-Object { '"' + $_ + '"' }) -join ' '
  cmd /c "`"$exe`" $quoted > `"$file`" 2>&1"
} else {
  & $exe @larpArgs
}
exit $LASTEXITCODE
