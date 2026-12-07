# Mean frame time over the cut, from a run log's 5 s fps lines: from -From to -To seconds after the
# story starts (the first window of over 500 draws a frame; the menus draw ~13), frames over time.
param([string]$Log = '', [double]$From = 60, [double]$To = 200)
$ErrorActionPreference = 'Stop'
if (-not $Log) { $Log = Get-ChildItem (Join-Path $env:LOCALAPPDATA 'larp\logs') -Filter 'run-*.log' | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName }
$story = $null
$frames = 0.0; $ms = 0.0; $worst = 0.0; $n = 0
foreach ($raw in [IO.File]::ReadLines($Log)) {
  $line = $raw -replace '\x1b\[[0-9;]*m', ''
  if ($line -notmatch '^(\S+)Z .*larp_gpu::host: ') { continue }
  $t = [datetime]::Parse($matches[1])
  if (-not $story) {
    if ($line -match ' (\d+) draws/frame' -and [int]$matches[1] -gt 500) { $story = $t }
    continue
  }
  $s = ($t - $story).TotalSeconds
  if ($s -lt $From -or $s -gt $To) { continue }
  if ($line -match ' ([\d.]+) fps, ([\d.]+) ms/frame') { $f = [double]$matches[1] * 5; $frames += $f; $ms += $f * [double]$matches[2]; $n++ }
  elseif ($line -match 'longest ([\d.]+);') { $worst = [Math]::Max($worst, [double]$matches[1]) }
}
if (-not $story) { 'no story load found'; return }
'{0}: story at {1:HH:mm:ss}; {2:N0}-{3:N0} s after: {4} windows, mean {5:N1} ms/frame ({6:N1} fps), worst frame {7:N0} ms' -f (Split-Path $Log -Leaf), $story, $From, $To, $n, ($ms / [Math]::Max(1, $frames)), (1000 * $frames / [Math]::Max(1, $ms)), $worst
