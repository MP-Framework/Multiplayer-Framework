# For each GPU idle gap over -Min ms (gpu.csv from tracy-csvexport -g): where the title's
# ExecuteCommandLists that ended it stood (ecl.csv, a -u export of "the title's ExecuteCommandLists").
#   late title: the call began inside the gap (the title had not handed its lists over yet)
#   slow larp:  the call began before the gap (larp's own work inside the call held the lists back)
param([Parameter(Mandatory)] [string]$Gpu, [Parameter(Mandatory)] [string]$Ecl, [int]$Frames = 1, [double]$Min = 2)
$ErrorActionPreference = 'Stop'
if (-not ('GapEcl1' -as [type])) {
  Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
public static class GapEcl1 {
  public static string[] Run(string gpu, string ecl, int frames, double minMs) {
    var st = new List<long>(); var en = new List<long>();
    foreach (var line in File.ReadLines(gpu)) {
      int b = line.LastIndexOf(','); if (b < 0) continue;
      int a = line.LastIndexOf(',', b - 1); if (a < 0) continue;
      long start, ns;
      if (!long.TryParse(line.Substring(a + 1, b - a - 1), out start) || !long.TryParse(line.Substring(b + 1), out ns)) continue;
      st.Add(start); en.Add(start + ns);
    }
    var order = Enumerable.Range(0, st.Count).ToArray(); Array.Sort(st.ToArray(), order);
    var gaps = new List<Tuple<long, long>>(); long ce = -1; long min = (long)(minMs * 1e6);
    foreach (var i in order) { if (ce >= 0 && st[i] - ce > min) gaps.Add(Tuple.Create(ce, st[i])); if (en[i] > ce) ce = en[i]; }
    var es = new List<long>(); var ed = new List<long>();
    foreach (var line in File.ReadLines(ecl)) {
      var p = line.Split(','); long s, d; if (p.Length < 6 || !long.TryParse(p[3], out s) || !long.TryParse(p[4], out d)) continue; es.Add(s); ed.Add(d);
    }
    var ea = es.ToArray(); var eo = Enumerable.Range(0, ea.Length).ToArray(); Array.Sort(ea, eo);
    long lateT = 0, slowL = 0, none = 0; int nLate = 0, nSlow = 0;
    long inCallBeforeGap = 0, callToGpu = 0; var hist = new long[8];
    foreach (var g in gaps) {
      long len = g.Item2 - g.Item1;
      int k = Array.BinarySearch(ea, g.Item2); if (k < 0) k = ~k - 1;
      if (k < 0) { none += len; continue; }
      long cs = ea[k], cd = ed[eo[k]];
      if (cs >= g.Item1) { lateT += len; nLate++; callToGpu += g.Item2 - cs; }
      else { slowL += len; nSlow++; inCallBeforeGap += g.Item1 - cs; }
      long late = g.Item2 - cs; int h = late < 500000 ? 0 : late < 1000000 ? 1 : late < 2000000 ? 2 : late < 4000000 ? 3 : late < 8000000 ? 4 : late < 16000000 ? 5 : 6; hist[h] += len;
    }
    int f = Math.Max(1, frames);
    var o = new List<string>();
    o.Add(string.Format("gaps over {0} ms: {1}, {2:N2} ms/frame", minMs, gaps.Count, gaps.Sum(g => g.Item2 - g.Item1) / 1e6 / f));
    o.Add(string.Format("late title (call began in the gap): {0} gaps, {1:N2} ms/frame; call start to GPU start avg {2:N2} ms", nLate, lateT / 1e6 / f, nLate > 0 ? callToGpu / 1e6 / nLate : 0));
    o.Add(string.Format("slow larp (call began before the gap): {0} gaps, {1:N2} ms/frame; call already running {2:N2} ms avg when the GPU ran dry", nSlow, slowL / 1e6 / f, nSlow > 0 ? inCallBeforeGap / 1e6 / nSlow : 0));
    o.Add(string.Format("no call before: {0:N2} ms/frame", none / 1e6 / f));
    string[] lab = { "<0.5", "0.5-1", "1-2", "2-4", "4-8", "8-16", ">16" };
    o.Add("gap ms/frame by (GPU start - call start): " + string.Join("  ", Enumerable.Range(0, 7).Select(i => lab[i] + " " + (hist[i] / 1e6 / f).ToString("N2"))));
    return o.ToArray();
  }
}
'@
}
[GapEcl1]::Run((Resolve-Path $Gpu).Path, (Resolve-Path $Ecl).Path, $Frames, $Min)
