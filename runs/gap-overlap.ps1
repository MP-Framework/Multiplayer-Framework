# What CPU zones ran while the GPU sat idle: each GPU gap over -Min ms (gpu.csv, a -g export)
# against the zones of a -u export (-Cpu), summing per zone name the time each overlapped a gap
# (ms/frame), and how many gaps it overlapped. A gap with nothing of -Cpu running counts as none.
param([Parameter(Mandatory)] [string]$Gpu, [Parameter(Mandatory)] [string]$Cpu, [int]$Frames = 1, [double]$Min = 1, [int]$Top = 25)
$ErrorActionPreference = 'Stop'
if (-not ('GapOverlap1' -as [type])) {
  Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
public static class GapOverlap1 {
  public static string[] Run(string gpu, string cpu, int frames, double minMs, int top) {
    var st = new List<long>(); var en = new List<long>();
    foreach (var line in File.ReadLines(gpu)) {
      int b = line.LastIndexOf(','); if (b < 0) continue;
      int a = line.LastIndexOf(',', b - 1); if (a < 0) continue;
      long start, ns;
      if (!long.TryParse(line.Substring(a + 1, b - a - 1), out start) || !long.TryParse(line.Substring(b + 1), out ns)) continue;
      st.Add(start); en.Add(start + ns);
    }
    var order = Enumerable.Range(0, st.Count).ToArray(); Array.Sort(st.ToArray(), order);
    var gs = new List<long>(); var ge = new List<long>(); long ce = -1; long min = (long)(minMs * 1e6);
    foreach (var i in order) { if (ce >= 0 && st[i] - ce > min) { gs.Add(ce); ge.Add(st[i]); } if (en[i] > ce) ce = en[i]; }
    var gsa = gs.ToArray(); var gea = ge.ToArray();
    var sum = new Dictionary<string, long[]>(); var covered = new bool[gsa.Length];
    foreach (var line in File.ReadLines(cpu)) {
      var p = line.Split(','); int n = p.Length; if (n < 7) continue;
      long s, d; if (!long.TryParse(p[n - 4], out s) || !long.TryParse(p[n - 3], out d)) continue;
      string name = string.Join(",", p, 0, n - 6); long e = s + d;
      int k = Array.BinarySearch(gsa, s); if (k < 0) k = ~k - 1; if (k < 0) k = 0;
      for (; k < gsa.Length && gsa[k] < e; k++) {
        long o = Math.Min(e, gea[k]) - Math.Max(s, gsa[k]); if (o <= 0) continue;
        long[] v; if (!sum.TryGetValue(name, out v)) { v = new long[2]; sum[name] = v; } v[0]++; v[1] += o; covered[k] = true;
      }
    }
    int f = Math.Max(1, frames); long total = 0, bare = 0;
    for (int k = 0; k < gsa.Length; k++) { total += gea[k] - gsa[k]; if (!covered[k]) bare += gea[k] - gsa[k]; }
    var r = new List<string>();
    r.Add(string.Format("gaps over {0} ms: {1}, {2:N2} ms/frame; with none of these zones running: {3:N2} ms/frame", minMs, gsa.Length, total / 1e6 / f, bare / 1e6 / f));
    foreach (var kv in sum.OrderByDescending(k => k.Value[1]).Take(top))
      r.Add(string.Format("{0,8:N2} ms/f in {1,6} gaps  {2}", kv.Value[1] / 1e6 / f, kv.Value[0], kv.Key));
    return r.ToArray();
  }
}
'@
}
[GapOverlap1]::Run((Resolve-Path $Gpu).Path, (Resolve-Path $Cpu).Path, $Frames, $Min, $Top)
