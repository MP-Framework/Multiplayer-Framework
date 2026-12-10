[CmdletBinding()]
param([Parameter(Mandatory)][string]$NeoRoot)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath $NeoRoot).Path
$bin = Join-Path $root 'bin'
$exe = Join-Path $bin 'larp.exe'
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Neo executable missing: $exe" }
Write-Output "Neo executable: $exe"
Write-Output "SHA256: $((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant())"

# The environment wins over neo-switches.txt in Test 5. Stock launch.ps1 clears
# inherited LARP_ variables, so also show the switch used by that launcher.
$switchFile = Join-Path $bin 'neo-switches.txt'
if (Test-Path -LiteralPath $switchFile) {
    Get-Content -LiteralPath $switchFile | Where-Object { $_ -match '^\s*LARP_NO_MODS\s*=' } |
        ForEach-Object { Write-Output "neo-switches.txt: $_" }
}
Write-Output "Current shell LARP_NO_MODS: $env:LARP_NO_MODS"
if ($env:LARP_NO_MODS -eq '1') { Write-Warning 'This shell disables the DLL scan for direct launches.' }

$dirs = @((Join-Path $root 'mods'), (Join-Path $bin 'mods'), (Join-Path $env:LOCALAPPDATA 'larp-neo/mods'))
$seen = @{}
$selectedHost = $null
foreach ($dir in $dirs) {
    Write-Output "Scanning: $dir"
    if (!(Test-Path -LiteralPath $dir -PathType Container)) { continue }
    foreach ($file in (Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Extension -in '.dll','.asi' } | Sort-Object Name)) {
        if ($seen.ContainsKey($file.Name)) {
            Write-Warning "Ignored duplicate: $($file.FullName); first candidate is $($seen[$file.Name]) (even if it fails to load)."
            continue
        }
        $seen[$file.Name] = $file.FullName
        Write-Output "Loader candidate: $($file.FullName)"
        if ($file.Name -ieq 'sixm_host.dll') { $selectedHost = $file }
    }
}
if (!$selectedHost) { throw 'sixm_host.dll is absent from all three folders Neo scans. Nested folders are not scanned.' }
Write-Output "Selected bridge SHA256: $((Get-FileHash -LiteralPath $selectedHost.FullName -Algorithm SHA256).Hash.ToLowerInvariant())"
$nested = Join-Path $selectedHost.DirectoryName 'sixm/sixm.dll'
$flat = Join-Path $selectedHost.DirectoryName 'sixm.dll'
if (Test-Path -LiteralPath $nested -PathType Leaf) { Write-Output "Client: $nested" }
elseif (Test-Path -LiteralPath $flat -PathType Leaf) { Write-Output "Client: $flat (requires bridge v0.1.1 or newer)" }
else { Write-Warning "Client missing: expected $nested or $flat" }

foreach ($log in @((Join-Path $root 'logs/play.log'), (Join-Path $root 'logs/sixm-neo.err.log'), (Join-Path $selectedHost.DirectoryName 'sixm-host.log'))) {
    if (Test-Path -LiteralPath $log) {
        Write-Output "Log evidence: $log (modified $((Get-Item -LiteralPath $log).LastWriteTime))"
        Get-Content -LiteralPath $log -Tail 400 | Select-String -Pattern 'sixm|mod loaded|mod failed|not installed|Windows error' |
            Select-Object -Last 18 | ForEach-Object { Write-Output $_.Line }
    }
}
Write-Output 'Neo scans DLLs once at startup. Installing or moving files during a running session requires a restart.'
