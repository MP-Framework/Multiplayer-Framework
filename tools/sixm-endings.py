"""How sessions ended, from a server's logs: closed, crashed, lost, hung.

    python tools/sixm-endings.py <server log> [more logs]

A session that timed out is matched with what the same player's next join said
about it (`ev=ended`, `ev=back`, `ev=title_crash`). No names are printed.
"""
import collections
import re
import sys

JOINED = re.compile(r"#(\d+) .* \(([0-9a-f]{8})\) in; ")
OUT = re.compile(r"#(\d+) .* out: (.*)$")
STATS = re.compile(r"STATS from=(\d+) ev=(ended|back|title_crash)(?: how=(\w+))?(?: code=(\w+))?")


def main(paths):
    sessions, open_, last = [], {}, {}
    for path in paths:
        open_.clear()
        for line in open(path, encoding="utf-8", errors="replace"):
            line = line.rstrip()
            if m := STATS.search(line):
                key = open_.get(m[1])
                before = last.get(key)
                # Only for an ending the server could not explain itself.
                if before and before["why"].startswith("timed out") and not before["told"]:
                    before["told"] = {"title_crash": "crash", "back": "lost connection"}.get(m[2]) or " ".join(x for x in (m[3], m[4]) if x)
            elif m := JOINED.search(line):
                open_[m[1]] = m[2]
            elif (m := OUT.search(line)) and "old connection" not in line and m[1] in open_:
                s = {"why": re.sub(r" \d+ s before", "", m[2]), "told": ""}
                sessions.append(s)
                last[open_[m[1]]] = s
    count = collections.Counter(s["why"] + (f"; next join: {s['told']}" if s["told"] else "") for s in sessions)
    for why, n in count.most_common():
        print(f"{n:5} {100 * n / len(sessions):4.0f}%  {why}")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main(sys.argv[1:] or sys.exit(__doc__))
