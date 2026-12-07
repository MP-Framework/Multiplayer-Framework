# Lists the zone events of a Tracy trace longer than -MinMs, in time order, for the given zone
# name filters: each filter is exported to a file by tracy-csvexport, then scanned line by line.
param([Parameter(Mandatory)] [string]$Trace, [double]$MinMs = 100, [string[]]$Filters)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
$x = Join-Path $repo 'tools\tracy-0.14.1\tracy-csvexport.exe'
$dir = Join-Path (Split-Path $Trace) ('zones-' + [IO.Path]::GetFileNameWithoutExtension($Trace))
New-Item -ItemType Directory -Force $dir | Out-Null
$min = $MinMs * 1e6
$rows = [System.Collections.Generic.List[object]]::new()
foreach ($f in $Filters) {
  $file = Join-Path $dir (($f -replace '[^\w]+', '_') + '.csv')
  if (-not (Test-Path $file)) { & $x -u -f $f $Trace | Set-Content -Encoding ascii $file }
  foreach ($line in [IO.File]::ReadLines($file)) {
    # name,src_file,src_line,ns_since_start,exec_time_ns,thread,value: read from the end (a name
    # can hold commas).
    $p = $line.Split(',')
    $n = $p.Count
    if ($n -lt 7 -or $line.StartsWith('name,src_file')) { continue }
    $ns = 0.0
    if (-not [double]::TryParse($p[$n - 3], [ref]$ns) -or $ns -lt $min) { continue }
    $name = ($p[0..($n - 7)] -join ',')
    $rows.Add([pscustomobject]@{ start_s = [math]::Round([double]$p[$n - 4] / 1e9, 3); ms = [math]::Round($ns / 1e6, 1); thread = $p[$n - 2]; zone = $name })
  }
}
$rows | Sort-Object start_s | Format-Table -AutoSize | Out-String -Width 200
