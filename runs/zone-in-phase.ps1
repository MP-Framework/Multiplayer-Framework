# Which zone of -Outer (a -u export, e.g. "title records phase N") each zone of -Inner (a -u export)
# ran inside, on the same thread: per outer name, how many inner zones and their time.
param([Parameter(Mandatory)] [string]$Inner, [Parameter(Mandatory)] [string]$Outer, [string]$Name = '')
$ErrorActionPreference = 'Stop'
function Read-Zones([string]$path, [string]$only) {
  $rows = [System.Collections.Generic.List[object]]::new()
  foreach ($line in [IO.File]::ReadLines((Resolve-Path $path))) {
    $p = $line.Split(','); $n = $p.Count
    if ($n -lt 7 -or $line.StartsWith('name,')) { continue }
    $name = ($p[0..($n - 7)] -join ',')
    if ($only -and $name -ne $only) { continue }
    $rows.Add([pscustomobject]@{ name = $name; s = [long]$p[$n - 4]; e = [long]$p[$n - 4] + [long]$p[$n - 3]; t = $p[$n - 2] })
  }
  $rows
}
$in = Read-Zones $Inner $Name
$out = Read-Zones $Outer '' | Group-Object t -AsHashTable
$sum = @{}
foreach ($z in $in) {
  $hit = 'outside any'
  if ($out.ContainsKey($z.t)) { foreach ($o in $out[$z.t]) { if ($o.s -le $z.s -and $o.e -ge $z.e) { $hit = $o.name; break } } }
  if (-not $sum.ContainsKey($hit)) { $sum[$hit] = @(0, 0.0) }
  $sum[$hit] = @(($sum[$hit][0] + 1), ($sum[$hit][1] + ($z.e - $z.s) / 1e6))
}
$sum.GetEnumerator() | Sort-Object { $_.Value[1] } -Descending | ForEach-Object { '{0,6} zones {1,10:N1} ms  {2}' -f $_.Value[0], $_.Value[1], $_.Key }
