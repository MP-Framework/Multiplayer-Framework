# Makes the sixm-server package for hosts: dist\sixm-server-p<protocol>.zip,
# from the release build (cargo build --release -p sixm-server first).
#
#   .\apps\sixm-server\package.ps1
#
# The zip holds sixm-server.exe, what `sixm-server init` writes (server.toml,
# admins.txt, resources\ with the chat and its README), HOSTING.md and
# start.bat. No key or certificate: each server makes its own at first start.

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$exe = Join-Path $root 'target\release\sixm-server.exe'
if (-not (Test-Path $exe)) { throw "no $exe: build it first (cargo build --release -p sixm-server)" }

$proto = Select-String -Path (Join-Path $root 'crates\larp-net\src\proto.rs') -Pattern '^pub const VERSION: u32 = (\d+);' |
    ForEach-Object { $_.Matches[0].Groups[1].Value } | Select-Object -First 1
if (-not $proto) { throw 'no protocol version in proto.rs' }

$name = "sixm-server-p$proto"
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item $exe $stage
Push-Location $stage
try { & .\sixm-server.exe init | Out-Null; if ($LASTEXITCODE) { throw "init failed ($LASTEXITCODE)" } }
finally { Pop-Location }
Copy-Item (Join-Path $PSScriptRoot 'HOSTING.md') $stage
Set-Content -Path (Join-Path $stage 'start.bat') -Encoding ascii -Value @'
@echo off
rem Starts the sixm server with server.toml's settings. Close the window (or Ctrl+C) to stop it.
cd /d "%~dp0"
sixm-server.exe %*
pause
'@

foreach ($must in 'sixm-server.exe', 'server.toml', 'admins.txt', 'start.bat', 'HOSTING.md', 'resources\chat\resource.toml', 'resources\README.md') {
    if (-not (Test-Path (Join-Path $stage $must))) { throw "the package lacks $must" }
}
foreach ($never in '*.key', '*.cert') {
    if (Get-ChildItem $stage -Recurse -Filter $never) { throw "the package holds a $never file" }
}

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path $stage -DestinationPath $zip
$size = [math]::Round((Get-Item $zip).Length / 1MB, 1)
"made dist\$name.zip ($size MB)"
Get-ChildItem $stage -Recurse -File | ForEach-Object { '  ' + $_.FullName.Substring($stage.Length + 1) }
