# GPU time of a Tracy trace's GPU zones (tracy-csvexport -g output): how busy the card was (merged
# intervals over the span) and the zones with the most GPU time, per frame. The parsing is C#
# (millions of lines).
#   -Within <name>: only the zones that lie inside a zone of that name (its children, by time).
param([Parameter(Mandatory)] [string]$Csv, [int]$Frames = 0, [int]$Top = 30, [string]$Within = '')
$ErrorActionPreference = 'Stop'
if (-not ('GpuZones2' -as [type])) {
  Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
public static class GpuZones2 {
  public static string[] Run(string path, int frames, int top, string within) {
    var names = new Dictionary<string, long[]>();
    var all = new List<Tuple<string, long, long>>();
    var starts = new List<long>(); var ends = new List<long>();
    foreach (var line in File.ReadLines(path)) {
      if (line.StartsWith("name,")) continue;
      int b = line.LastIndexOf(','); if (b < 0) continue;
      int a = line.LastIndexOf(',', b - 1); if (a < 0) continue;
      int s = line.LastIndexOf(',', a - 1); if (s < 0) continue;
      long start, ns;
      if (!long.TryParse(line.Substring(a + 1, b - a - 1), out start) || !long.TryParse(line.Substring(b + 1), out ns)) continue;
      string name = line.Substring(0, s);
      long[] e; if (!names.TryGetValue(name, out e)) { e = new long[2]; names[name] = e; }
      e[0]++; e[1] += ns;
      if (within.Length > 0) all.Add(Tuple.Create(name, start, start + ns));
      starts.Add(start); ends.Add(start + ns);
    }
    var order = Enumerable.Range(0, starts.Count).ToArray();
    var keys = starts.ToArray();
    Array.Sort(keys, order);
    long busy = 0, cs = -1, ce = -1;
    foreach (var i in order) {
      long st = starts[i], en = ends[i];
      if (st > ce) { if (ce > cs) busy += ce - cs; cs = st; ce = en; } else if (en > ce) ce = en;
    }
    if (ce > cs) busy += ce - cs;
    long span = ends.Max() - keys[0];
    var o = new List<string>();
    if (within.Length > 0) {
      var outer = all.Where(z => z.Item1 == within).OrderBy(z => z.Item2).ToArray();
      var os = outer.Select(z => z.Item2).ToArray();
      var inner = new Dictionary<string, long[]>();
      foreach (var z in all) { if (z.Item1 == within) continue; int k = Array.BinarySearch(os, z.Item2); if (k < 0) k = ~k - 1; if (k < 0) continue; if (z.Item3 > outer[k].Item3) continue; long[] e; if (!inner.TryGetValue(z.Item1, out e)) { e = new long[2]; inner[z.Item1] = e; } e[0]++; e[1] += z.Item3 - z.Item2; }
      names = inner;
      o.Add(string.Format("inside {0}: {1} zones of it", within, outer.Length));
    }
    o.Add(string.Format("GPU zones: {0:N0}; span {1:N1} s; busy {2:N1} s ({3:P0})", starts.Count, span / 1e9, busy / 1e9, busy / (double)span));
    int div = Math.Max(1, frames);
    if (frames > 0) o.Add(string.Format("busy per frame: {0:N1} ms over {1} frames", busy / 1e6 / frames, frames));
    foreach (var kv in names.OrderByDescending(k => k.Value[1]).Take(top))
      o.Add(string.Format("{0,9:N2} ms/f {1,9} n {2,8:N1} us  {3}", kv.Value[1] / 1e6 / div, kv.Value[0], kv.Value[1] / 1e3 / kv.Value[0], kv.Key));
    return o.ToArray();
  }
}
'@
}
[GpuZones2]::Run((Resolve-Path $Csv).Path, $Frames, $Top, $Within)
