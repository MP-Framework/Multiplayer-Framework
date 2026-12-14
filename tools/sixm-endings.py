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


def endings(runs):
    """Only the immediately following admission can explain a timeout.

    A build change is fine, including a new file and id. An intervening
    admission with no OUT consumes the chance, even if it sends no stats.

    >>> first = ["#1 x (aaaaaaaa) in; ok", "STATS from=1 ev=join build=184",
    ...          "#1 x out: timed out"]
    >>> next_run = ["#2 x (aaaaaaaa) in; ok", "STATS from=2 ev=join build=185",
    ...             "STATS from=2 ev=ended how=closed"]
    >>> endings([first, next_run])[0]["told"]
    'closed'
    >>> endings([first, ["#3 x (aaaaaaaa) in; ok"], next_run])[0]["told"]
    ''
    >>> endings([first, next_run[:1] + next_run])[0]["told"]
    ''
    >>> endings([first + ["#2 y (bbbbbbbb) in; ok", next_run[-1]]])[0]["told"]
    ''
    >>> endings([first + [next_run[-1].replace("from=2", "from=1")]])[0]["told"]
    ''
    """
    sessions, open_, last = [], {}, {}
    for lines in runs:
        open_.clear()
        for line in lines:
            line = line.rstrip()
            if m := STATS.search(line):
                current = open_.get(m[1])
                before = current and current[1]
                # Only for an ending the server could not explain itself.
                if before and before["why"] == "timed out" and not before["told"]:
                    before["told"] = {"title_crash": "crash", "back": "lost connection"}.get(m[2]) or " ".join(x for x in (m[3], m[4]) if x)
            elif m := JOINED.search(line):
                open_[m[1]] = (m[2], last.pop(m[2], None))
            elif (m := OUT.search(line)) and "old connection" not in line and m[1] in open_:
                s = {"why": re.sub(r" \d+ s before", "", m[2]), "told": ""}
                sessions.append(s)
                key, _ = open_.pop(m[1])
                last[key] = s
    return sessions


def logs(paths):
    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as lines:
            yield lines


def main(paths):
    sessions = endings(logs(paths))
    count = collections.Counter(s["why"] + (f"; next join: {s['told']}" if s["told"] else "") for s in sessions)
    for why, n in count.most_common():
        print(f"{n:5} {100 * n / len(sessions):4.0f}%  {why}")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main(sys.argv[1:] or sys.exit(__doc__))
