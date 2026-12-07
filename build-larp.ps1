<#
  Builds larp on this PC. Visual Studio's instance registry is missing here, so Rust cannot find
  MSVC's link.exe on its own: the build runs inside vcvars64.bat's environment.
  (Do not build from Git Bash: its /usr/bin/link shadows MSVC's link.exe.)

    .\build-larp.ps1          # release build
    .\build-larp.ps1 -Diag    # diagnostics build (target\diag), more logging and debug switches
#>
param([switch]$Diag)

$vcvars = 'C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat'
if (-not (Test-Path $vcvars)) { $vcvars = 'C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat' }

$cargo = if ($Diag) { 'cargo build --profile diag -p larp -p example-trainer -p larp-freemode --features larp/diagnostics' } else { 'cargo build --release -p larp -p example-trainer -p larp-freemode' }
Push-Location $PSScriptRoot
try {
  cmd /c "`"$vcvars`" >nul && $cargo"
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  # The sample mod, where run-larp.ps1 -Mods loads mods from.
  $mods = Join-Path $env:LOCALAPPDATA 'larp\mods'
  New-Item -ItemType Directory -Force $mods | Out-Null
  $built = if ($Diag) { 'target\diag\example_trainer.dll' } else { 'target\release\example_trainer.dll' }
  Copy-Item $built $mods -Force
  # larp_freemode.dll is built beside it but not put in the mods folder: it
  # turns the story's missions off. Copy it there for free roam.
  # Runtime DLLs larp loads from beside its exe (copied from the release folder into diag's).
  if ($Diag) {
    $from = 'target\release'; $to = 'target\diag'
    if (Test-Path "$from\D3D12") { Copy-Item "$from\D3D12" $to -Recurse -Force }
    Get-ChildItem $from -Filter *.dll -File | Copy-Item -Destination $to -Force
  }
} finally { Pop-Location }
