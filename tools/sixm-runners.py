"""Which runners players join with, from a server's log: `python tools/sixm-runners.py <log>...`

Counts each player once per runner, from the `ev=join ... runner=<word>` lines (build 192+)."""
import collections, glob, re, sys

IN = re.compile(r"#(\d+) .*\(([0-9a-f]{8})\) in; ")
JOIN = re.compile(r"STATS from=(\d+) ev=join .*runner=([a-z]+)")


def main(paths):
    seen = set()
    for path in (p for a in paths for p in sorted(glob.glob(a)) or [a]):
        who = {}
        for line in open(path, encoding="utf-8", errors="replace"):
            if m := IN.search(line):
                who[m[1]] = m[2]
            elif m := JOIN.search(line):
                seen.add((who.get(m[1], f"{path}#{m[1]}"), m[2]))
    count = collections.Counter(runner for _, runner in seen)
    if not count:
        return print("no runner words yet (players on build 192 or later send them)")
    for runner, n in count.most_common():
        print(f"{n:5} {runner}")


if __name__ == "__main__":
    main(sys.argv[1:])
