"""Sums up the STATS lines of a sixm-server's output (the `stats` resource).

    python tools/sixm-stats.py servers/public/server.log [--last 50]

Only the numbers of those lines are read and shown: nothing else in the log.
"""

import re
import sys


def main():
    args = sys.argv[1:]
    last = int(args[args.index("--last") + 1]) if "--last" in args else 0
    rows = []
    with open(args[0], encoding="utf-8", errors="replace") as log:
        for line in log:
            i = line.find("STATS ")
            if i >= 0:
                rows.append({k: float(v) for k, v in re.findall(r"(\w+)=(-?[\d.]+)", line[i:])})
    if last:
        rows = rows[-last:]
    if not rows:
        print("no STATS lines")
        return
    pairs = {}
    for r in rows:
        pairs.setdefault((int(r.get("from", 0)), int(r.get("peer", 0))), []).append(r)
    for (seen_by, peer), w in sorted(pairs.items()):
        total = lambda k: sum(r.get(k, 0) for r in w)
        most = lambda k: max(r.get(k, 0) for r in w)
        frames, drove, got, lost = total("frames"), total("drove"), total("got"), total("lost")
        mean = lambda k: sum(r.get(k, 0) * r.get("drove", 0) for r in w) / drove if drove else 0
        print(f"player {seen_by} seeing player {peer}: {len(w)} windows of 10 s")
        print(f"  the watching game's frames: longest {most('frame_max_ms'):.0f} ms, {frames / (10 * len(w)):.0f} a second")
        print(f"  network: {100 * lost / max(1, got + lost):.1f}% lost, longest wait {most('wait_max_ms'):.0f} ms, "
              f"guessing {100 * total('late') / max(1, frames):.0f}% of frames, round trip {most('rtt_ms'):.0f} ms")
        if drove:
            print(f"  their car: {mean('off_m'):.2f} m off (most {most('off_max_m'):.1f}), put in place {total('snaps'):.0f} times, "
                  f"shake {mean('shake_flat'):.2f} flat {mean('shake_up'):.3f} up")


main()
