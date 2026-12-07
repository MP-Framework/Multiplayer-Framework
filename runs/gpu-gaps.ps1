# GPU idle gaps in a Tracy trace's GPU zones (tracy-csvexport -g output): every stretch over -Min ms
# with no GPU zone running, summed by the zone that ended just before it and the one that started
# just after it, per frame. The parsing is C# (millions of lines).
param([Parameter(Mandatory)] [string]$Csv, [int]$Frames = 1, [double]$Min = 0.5, [int]$Top = 25)
$ErrorActionPreference = 'Stop'
if (-not ('GpuGaps1' -as [type])) {
  Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
public static class GpuGaps1 {
  public static string[] Run(string path, int frames, double minMs, int top) {
    var names = new List<string>(); var ids = new Dictionary<string, int>();
    var st = new List<long>(); var en = new List<long>(); var nm = new List<int>();
    foreach (var line in File.ReadLines(path)) {
      if (line.StartsWith("name,")) continue;
      int b = line.LastIndexOf(','); if (b < 0) continue;
      int a = line.LastIndexOf(',', b - 1); if (a < 0) continue;
      int s = line.LastIndexOf(',', a - 1); if (s < 0) continue;
      long start, ns;
      if (!long.TryParse(line.Substring(a + 1, b - a - 1), out start) || !long.TryParse(line.Substring(b + 1), out ns)) continue;
      string name = line.Substring(0, s);
      int id; if (!ids.TryGetValue(name, out id)) { id = names.Count; names.Add(name); ids[name] = id; }
      st.Add(start); en.Add(start + ns); nm.Add(id);
    }
    var order = Enumerable.Range(0, st.Count).ToArray();
    Array.Sort(st.ToArray(), order);
    long min = (long)(minMs * 1e6);
    var before = new Dictionary<string, long[]>(); var after = new Dictionary<string, long[]>(); var pair = new Dictionary<string, long[]>();
    long ce = -1; int last = -1; long total = 0, count = 0;
    var sizes = new long[6]; var edges = new long[] { 1000000, 2000000, 4000000, 8000000, 16000000, long.MaxValue };
    foreach (var i in order) {
      if (last >= 0 && st[i] - ce > min) {
        long g = st[i] - ce; total += g; count++;
        for (int k = 0; k < edges.Length; k++) if (g < edges[k]) { sizes[k] += g; break; }
        Add(before, names[nm[last]], g); Add(after, names[nm[i]], g); Add(pair, names[nm[last]] + "  ->  " + names[nm[i]], g);
      }
      if (en[i] > ce) { ce = en[i]; last = i; }
    }
    var o = new List<string>();
    int f = Math.Max(1, frames);
    o.Add(string.Format("gaps over {0} ms: {1:N0}, {2:N2} ms/frame over {3} frames", minMs, count, total / 1e6 / f, f));
    string[] lab = { "<1", "1-2", "2-4", "4-8", "8-16", ">16" };
    o.Add("by size (ms/frame): " + string.Join("  ", Enumerable.Range(0, 6).Select(k => lab[k] + " ms " + (sizes[k] / 1e6 / f).ToString("N2"))));
    foreach (var t in new[] { Tuple.Create("ended before the gap", before), Tuple.Create("started after the gap", after), Tuple.Create("pair", pair) }) {
      o.Add("-- " + t.Item1);
      foreach (var kv in t.Item2.OrderByDescending(k => k.Value[1]).Take(top))
        o.Add(string.Format("{0,8:N2} ms/f {1,8} n {2,8:N2} ms avg  {3}", kv.Value[1] / 1e6 / f, kv.Value[0], kv.Value[1] / 1e6 / kv.Value[0], kv.Key));
    }
    return o.ToArray();
  }
  static void Add(Dictionary<string, long[]> d, string k, long g) { long[] e; if (!d.TryGetValue(k, out e)) { e = new long[2]; d[k] = e; } e[0]++; e[1] += g; }
}
'@
}
[GpuGaps1]::Run((Resolve-Path $Csv).Path, $Frames, $Min, $Top)
