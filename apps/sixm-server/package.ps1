# Makes the release zips from the release build (cargo build --release -p
# sixm-server -p sixm first): dist\sixm-server-p<protocol>.zip for hosts and
# dist\sixm-mod-p<protocol>.zip (sixm.dll) for players.
#
#   .\apps\sixm-server\package.ps1
#
# The zip holds sixm-server.exe, what `sixm-server init` writes (admins.txt,
# resources\ with the chat and its README), HOSTING.md and start.bat. No
# server.toml: the first start asks who may join, and writes it. No key or
# certificate: each server makes its own then too.
#
# -Exe <path>: this program (a release's scrubbed one), and only the hosts' zip.

param([string]$Exe)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
$serverOnly = [bool]$Exe
$exe = if ($Exe) { [IO.Path]::GetFullPath($Exe) } else { Join-Path $target 'release\sixm-server.exe' }
if (-not (Test-Path $exe)) { throw "no ${exe}: build it first (cargo build --release -p sixm-server)" }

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
Remove-Item (Join-Path $stage 'server.toml')
Copy-Item (Join-Path $PSScriptRoot 'HOSTING.md') $stage
Copy-Item (Join-Path $root 'NUI.md') $stage
# Keep the demo opt-in and outside the live resources folder.
$exampleStage = Join-Path $stage 'examples'
New-Item -ItemType Directory -Force $exampleStage | Out-Null
Copy-Item (Join-Path $root 'examples/nui_demo') $exampleStage -Recurse
# The stutter reports' resource, which `init` does not write.
Copy-Item (Join-Path $PSScriptRoot 'resources\stats') (Join-Path $stage 'resources') -Recurse
# Package runtime resources only; never ship synthetic test harnesses or fixtures.
$crashStage = Join-Path $stage 'resources\crash'
New-Item -ItemType Directory -Force $crashStage | Out-Null
foreach ($part in 'resource.toml', 'server.luau') {
    Copy-Item (Join-Path (Join-Path $PSScriptRoot 'resources\crash') $part) $crashStage
}
Copy-Item (Join-Path $PSScriptRoot 'resources\flight') (Join-Path $stage 'resources') -Recurse
Copy-Item (Join-Path $PSScriptRoot 'resources\peds') (Join-Path $stage 'resources') -Recurse
Copy-Item (Join-Path $PSScriptRoot 'resources\save') (Join-Path $stage 'resources') -Recurse
Remove-Item (Join-Path $stage 'resources\save\store.json') -ErrorAction SilentlyContinue
Copy-Item (Join-Path $PSScriptRoot 'resources\bug') (Join-Path $stage 'resources') -Recurse
Remove-Item (Join-Path $stage 'resources\bug\store.json') -ErrorAction SilentlyContinue
Set-Content -Path (Join-Path $stage 'start.bat') -Encoding ascii -Value @'
@echo off
rem Starts the sixm server with server.toml's settings. Close the window (or Ctrl+C) to stop it.
cd /d "%~dp0"
sixm-server.exe %*
pause
'@

foreach ($must in 'sixm-server.exe', 'admins.txt', 'start.bat', 'HOSTING.md', 'resources\chat\resource.toml', 'resources\README.md') {
    if (-not (Test-Path (Join-Path $stage $must))) { throw "the package lacks $must" }
}
foreach ($never in '*.key', '*.cert') {
    if (Get-ChildItem $stage -Recurse -Filter $never) { throw "the package holds a $never file" }
}

# A zip of `$dir` (as a folder of that name inside), with `/` in its paths:
# Windows PowerShell's Compress-Archive writes `\`, which other unzip tools
# take as part of a file name.
function New-Zip([string]$dir, [string]$zip) {
    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $top = Split-Path $dir -Leaf
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        Get-ChildItem $dir -Recurse -File | ForEach-Object {
            $name = ($top + '/' + $_.FullName.Substring($dir.Length + 1)).Replace([char]92, [char]47)
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $_.FullName, $name, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $archive.Dispose() }
}

# A binary must not hold the builder's home folder or user name (paths
# compiled in): build with debug info off and the home folder remapped.
function Assert-NoBuilderPaths([string]$file) {
    $bytes = [IO.File]::ReadAllBytes($file)
    $texts = [Text.Encoding]::ASCII.GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes)
    foreach ($s in $HOME, "\$env:USERNAME\") {
        foreach ($t in $texts) {
            if ($t.IndexOf($s, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "$(Split-Path $file -Leaf) holds this PC's home folder or user name: build with debug = false and RUSTFLAGS=--remap-path-prefix=<home>=~"
            }
        }
    }
}
Assert-NoBuilderPaths (Join-Path $stage 'sixm-server.exe')

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
New-Zip $stage $zip
$size = [math]::Round((Get-Item $zip).Length / 1MB, 1)
"made dist\$name.zip ($size MB)"
Get-ChildItem $stage -Recurse -File | ForEach-Object { '  ' + $_.FullName.Substring($stage.Length + 1) }

if ($serverOnly) { return }

# The players' zip: the mod and how to use it.
$dll = Join-Path $target 'release\sixm.dll'
if (-not (Test-Path $dll)) { throw "no ${dll}: build it first (cargo build --release -p sixm)" }
$modName = "sixm-mod-p$proto"
$modStage = Join-Path $dist $modName
if (Test-Path $modStage) { Remove-Item $modStage -Recurse -Force }
New-Item -ItemType Directory -Force $modStage | Out-Null
Copy-Item $dll $modStage
Assert-NoBuilderPaths (Join-Path $modStage 'sixm.dll')
Set-Content -Path (Join-Path $modStage 'README.txt') -Encoding utf8 -Value @"
sixm, protocol ${proto}: multiplayer for larp.

Install: copy sixm.dll into larp's mods folder (%LOCALAPPDATA%\larp\mods) and
start larp with mods on. larp loads it, and loads a newer copy while running.

Play, from the F8 console in the game:
  servers        the server list
  join 3         join the third server listed
  connect <address[:port]>   join a server by address
  name <name>    the name others see
  help           everything else

In a server: T opens the chat, / starts a command (/help lists them),
Enter sends, Esc closes.

A server must speak protocol $proto too; one that doesn't says so when you join.
"@
$modZip = Join-Path $dist "$modName.zip"
if (Test-Path $modZip) { Remove-Item $modZip -Force }
New-Zip $modStage $modZip
$size = [math]::Round((Get-Item $modZip).Length / 1MB, 1)
"made dist\$modName.zip ($size MB)"
