"""Where players' games crashed, from a server's log: `python tools/sixm-places.py <log>...`

Each `ev=crash_place` line (see mods/sixm/src/crash_place.rs), grouped by place, most players first."""
import collections, glob, re, sys

IN = re.compile(r"#(\d+) .*\(([0-9a-f]{8})\) in; ")
PLACE = re.compile(r"STATS from=(\d+) (ev=crash_place .*)")


def main(paths):
    seen, places = set(), collections.defaultdict(list)
    for path in (p for a in paths for p in sorted(glob.glob(a)) or [a]):
        who = {}
        for line in open(path, encoding="utf-8", errors="replace"):
            if m := IN.search(line):
                who[m[1]] = m[2]
            elif m := PLACE.search(line):
                f = dict(w.split("=", 1) for w in m[2].split() if "=" in w)
                player = who.get(m[1], f"{path}#{m[1]}")
                if "in" not in f or (player, m[2]) in seen:
                    continue
                seen.add((player, m[2]))
                places[f["code"], f["in"], f.get("off", "0")].append((player, f))
    if not places:
        return print("no crash places yet")
    for (code, module, off), hits in sorted(places.items(), key=lambda p: (-len({w for w, _ in p[1]}), -len(p[1]))):
        touch = {f"{k} {f[k]}" for _, f in hits for k in ("read", "write", "run") if k in f}
        ours = sum("sixm_working" in f for _, f in hits)
        print(f"{module}+0x{off}  {code}  {len(hits)} crashes, {len({w for w, _ in hits})} players, builds {','.join(sorted({f['build'] for _, f in hits}))}"
              + (f", {'/'.join(sorted(touch))}" if touch else "") + (f", during sixm's work {ours}x" if ours else ""))
        last = collections.Counter(f["last"] for _, f in hits if "last" in f)
        if last:
            print("    nearest known caller: " + ", ".join(f"{tag} {n}x" for tag, n in last.most_common()))
        for calls, n in collections.Counter(f.get("calls", "") for _, f in hits).most_common(2):
            print(f"    {n}x  {calls.replace('.', ' < ')}")


if __name__ == "__main__":
    main(sys.argv[1:]) if len(sys.argv) > 1 else print(__doc__)
