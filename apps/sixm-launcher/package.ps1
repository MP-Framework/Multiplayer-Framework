# Makes the portable Windows launcher ZIP. Build with tools/build_launcher.ps1.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$target = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
$exe = Join-Path $target 'release/sixm-launcher.exe'
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build sixm-launcher in release mode first.' }
& $exe --verify-host-package
if ($LASTEXITCODE) { throw 'The launcher does not contain the verified portable host; rebuild with tools/build_launcher.ps1.' }
$dist = Join-Path $root 'dist'
[void][IO.Directory]::CreateDirectory($dist)
$zip = Join-Path $dist 'SixM-Windows-Launcher.zip'
if (Test-Path -LiteralPath $zip) { throw 'Launcher ZIP already exists; move it aside before packaging.' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($file in @($exe, (Join-Path $PSScriptRoot 'launcher.bat'), (Join-Path $PSScriptRoot 'Open Mods Folder.bat'), (Join-Path $PSScriptRoot 'README.txt'))) {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file, (Split-Path $file -Leaf), [IO.Compression.CompressionLevel]::Optimal)
    }
} finally { $archive.Dispose() }
Write-Output $zip
