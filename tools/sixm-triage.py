"""Groups a sixm-server's logs into packages for fixing bugs: one per crash, one per player, and an index.

    python tools/sixm-triage.py servers/public [--out triage] [--keep-names]

Reads server.log and its rotated copies in the folder (server.log.MMDD-HHMM), and
resources/bug/store.json if there. Writes, under --out:

    index.md              every session: when, who (key), how long, how it ended, build, worst numbers
    crashes/<time>-<key>.md   a session that ended by timing out or sent a crash report: what the
                          game sent before the end (STATS/ev= lines), its crash report (CRASH lines),
                          bug reports around then, and the raw log lines about that session
    users/<key>.md        one player's sessions side by side

Players are named by the first 8 hex digits of their key. Names and addresses are left out
(--keep-names keeps names). Run it again any time; it rewrites its output.
"""

import collections
import datetime
import glob
import json
import os
import re
import sys

IP = re.compile(r"\d+\.\d+\.\d+\.\d+(:\d+)?")
JOIN = re.compile(r"^(\S+): #(\d+) (.+) \(([0-9a-f]{8})\) in; (\d+) players")
OUT = re.compile(r"^#(\d+) (.+?) out: (.*)$")
NUM = re.compile(r"(\w+)=(-?[\d.]+)")


def files(folder):
    """The logs oldest first, each with the date its lines are from."""
    rotated = []
    for p in glob.glob(os.path.join(folder, "server.log.*")):
        m = re.search(r"\.(\d{2})(\d{2})-(\d{4,6})$", p)
        if m:
            year = datetime.date.today().year
            rotated.append((datetime.date(year, int(m.group(1)), int(m.group(2))), m.group(3), p))
    rotated.sort(key=lambda r: (r[0], r[1]))
    out = [(d, p) for d, _, p in rotated]
    cur = os.path.join(folder, "server.log")
    if os.path.exists(cur):
        out.append((datetime.date.today(), cur))
    return out


class Session:
    def __init__(self, run, sid, key, name, at):
        self.run, self.id, self.key, self.name, self.start = run, sid, key, name, at
        self.end = None
        self.ended = "still in, or the server stopped"
        self.build = None
        self.stats = []  # (time, dict)
        self.events = []  # (time, text)
        self.raw = []  # (time, line)
        self.crash = collections.defaultdict(dict)  # id -> {n: text}
        self.flight = collections.defaultdict(dict)  # (id, why) -> {n: text}
        self.refusals = 0

    def minutes(self):
        if not self.end:
            return None
        return round((self.end - self.start).total_seconds() / 60, 1)


def parse(folder):
    sessions = []
    run = 0
    for day, path in files(folder):
        run += 1
        live = {}  # id -> session, for this file's server run
        prev = None
        with open(path, encoding="utf-8", errors="replace") as f:
            for line in f:
                line = line.rstrip("\n")
                m = re.match(r"^(\d\d):(\d\d):(\d\d) (.*)$", line)
                if not m:
                    continue
                h, mi, s, rest = (int(m.group(1)), int(m.group(2)), int(m.group(3)), m.group(4))
                t = datetime.datetime.combine(day, datetime.time(h, mi, s))
                if prev and t < prev - datetime.timedelta(hours=6):
                    day += datetime.timedelta(days=1)
                    t += datetime.timedelta(days=1)
                prev = t
                if rest.startswith("sixm-server on"):
                    live = {}
                j = JOIN.match(rest)
                if j:
                    sess = Session(run, int(j.group(2)), j.group(4), j.group(3), t)
                    live[sess.id] = sess
                    sessions.append(sess)
                    sess.raw.append((t, rest))
                    continue
                o = OUT.match(rest)
                if o and int(o.group(1)) in live:
                    sess = live.pop(int(o.group(1)))
                    sess.end, sess.ended = t, o.group(3).strip()
                    sess.raw.append((t, rest))
                    continue
                st = re.search(r"STATS from=(\d+) (.*)$", rest)
                if st and int(st.group(1)) in live:
                    sess = live[int(st.group(1))]
                    body = st.group(2)
                    if body.startswith("ev="):
                        sess.events.append((t, body))
                        b = re.search(r"build=(\d+)", body)
                        if b and body.startswith("ev=join"):
                            sess.build = int(b.group(1))
                    else:
                        sess.stats.append((t, {k: float(v) for k, v in NUM.findall(body)}))
                    continue
                c = re.search(r"CRASH from=(\d+) id=(\w+) n=(\d+) (.*)$", rest)
                if c and int(c.group(1)) in live:
                    live[int(c.group(1))].crash[c.group(2)][int(c.group(3))] = c.group(4)
                    continue
                fl = re.search(r"FLIGHT from=(\d+) id=(\w+) why=(\w+) n=(\d+) (.*)$", rest)
                if fl and int(fl.group(1)) in live:
                    live[int(fl.group(1))].flight[(fl.group(2), fl.group(3))][int(fl.group(4))] = fl.group(5)
                    continue
                mm = re.match(r"^#(\d+) may not remove", rest)
                if mm and int(mm.group(1)) in live:
                    live[int(mm.group(1))].refusals += 1
                    continue
                mm = re.match(r"^#(\d+) ", rest)
                if mm and int(mm.group(1)) in live:
                    live[int(mm.group(1))].raw.append((t, rest))
    return sessions


def worst(sess):
    rows = [r for _, r in sess.stats]
    if not rows:
        return {}
    return {
        "rtt_ms": max(r.get("rtt_ms", 0) for r in rows),
        "frame_max_ms": max(r.get("frame_max_ms", 0) for r in rows),
        "lost": sum(r.get("lost", 0) for r in rows),
        "wait_max_ms": max(r.get("wait_max_ms", 0) for r in rows),
        "off_max_m": max(r.get("off_max_m", 0) for r in rows),
        "snaps": sum(r.get("snaps", 0) for r in rows),
    }


def classify(sess):
    """A guess at why a session that timed out did."""
    if sess.crash:
        return "the game sent a crash report from its next run: it crashed"
    if "timed out" not in sess.ended:
        return "left on its own" if "bye" in sess.ended else sess.ended
    last = sess.stats[-1][1] if sess.stats else {}
    if not last:
        return "dropped before any numbers came: a failed or very short join"
    if last.get("frame_max_ms", 0) > 2000:
        return "the game stalled (frames over 2 s) just before: a hang or a hard crash"
    if last.get("wait_max_ms", 0) > 2000 or last.get("lost", 0) > 20:
        return "the network got bad (late or lost states) before the drop"
    return "stopped suddenly while healthy: the game closed or crashed, or the connection died"


def scrub(text, names):
    text = IP.sub("<ip>", text)
    for n in names:
        text = re.sub(r"(?<![\w])" + re.escape(n) + r"(?![\w])", "<name>", text)
    return text


def clock(t):
    return t.strftime("%m-%d %H:%M:%S") if t else "?"


def bugs_near(folder, t):
    p = os.path.join(folder, "resources", "bug", "store.json")
    out = []
    try:
        data = json.load(open(p, encoding="utf-8"))
    except Exception:
        return out
    for k, v in data.items():
        if isinstance(v, dict) and "text" in v and "up" in v:
            try:
                when = datetime.datetime.fromtimestamp(float(v["up"]))
            except Exception:
                continue
            if abs((when - t).total_seconds()) < 900:
                out.append((when, v))
    return out


def flight_summary(lines):
    """What the recorder shows, per puppet: what it did, worst error, passengers outside their car."""
    per = collections.defaultdict(lambda: {"do": collections.Counter(), "err": 0.0, "out": 0, "n": 0, "nolook": 0})
    for l in lines:
        m = re.search(r"(p\d+) do=(\S+) err=([\d.]+) .* in_car=(\d) ride=(\d) look=(\d+) dressed=(\d+) .*?(?:seat=(-?\d+))?", l)
        if not m:
            continue
        s = per[m.group(1)]
        s["n"] += 1
        s["do"][m.group(2)] += 1
        s["err"] = max(s["err"], float(m.group(3)))
        seat = re.search(r"seat=(-?\d+)", l)
        if seat and int(seat.group(1)) >= 0 and m.group(4) == "0":
            s["out"] += 1
        if m.group(6) == "0" or m.group(7) == "0":
            s["nolook"] += 1
    out = []
    for p, s in sorted(per.items()):
        out.append(f"- {p}: {s['n']} samples, worst error {s['err']:.1f} m, passenger outside its car in {s['out']}, no clothes read/dressed in {s['nolook']}; doing: " + ", ".join(f"{k} {v}" for k, v in s["do"].most_common(5)))
    return out


def write_flights(outdir, sess):
    n = 0
    for (rid, why), lines in sess.flight.items():
        ordered = [lines[i] for i in sorted(lines)]
        path = os.path.join(outdir, "flights", f"{sess.start.strftime('%m%d-%H%M')}-{sess.key}-{why}-{rid}.md")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        L = [f"# flight recorder {why}, player {sess.key}, in at {clock(sess.start)}, build {sess.build or '?'}", ""]
        L += flight_summary(ordered)
        L += ["", "Lines: `<ms in the game run> me|pN|E ...`, 4 a second, the last ~90 s. pN: do= what the puppet did, err= metres off, shown= where it is, st= what its player said, in_car/ride/look/dressed/snaps/held.", "```"] + ordered + ["```"]
        open(path, "w", encoding="utf-8").write(chr(10).join(L) + chr(10))
        n += 1
    return n


def write_crash(folder, outdir, sess, keep):
    names = [] if keep else [sess.name]
    stamp = sess.end.strftime("%m%d-%H%M%S") if sess.end else sess.start.strftime("%m%d-%H%M%S")
    path = os.path.join(outdir, "crashes", f"{stamp}-{sess.key}.md")
    L = [f"# {clock(sess.end or sess.start)}  player {sess.key}  build {sess.build or '?'}", ""]
    L += [f"- in at {clock(sess.start)}, {sess.minutes() or '?'} min, ended: {sess.ended}", f"- guess: {classify(sess)}", f"- worst numbers: {worst(sess)}", ""]
    if sess.crash:
        L.append("## Crash report from the game")
        for cid, lines in sess.crash.items():
            L.append(f"report {cid}:")
            L.append("```")
            L += [lines[i] for i in sorted(lines)]
            L.append("```")
    L.append("## Last numbers it sent (STATS)")
    L.append("```")
    for t, r in sess.stats[-12:]:
        L.append(clock(t) + " " + " ".join(f"{k}={v:g}" for k, v in r.items()))
    L.append("```")
    if sess.events:
        L.append("## Events (ev=)")
        L.append("```")
        L += [f"{clock(t)} {e}" for t, e in sess.events[-25:]]
        L.append("```")
    near = bugs_near(folder, sess.end or sess.start)
    if near:
        L.append("## Bug reports within 15 min")
        for when, v in near:
            L.append(f"- {clock(when)} {v.get('key', '')} {v.get('zone', '')}: {v.get('text', '')}")
    L.append("## Server log lines about it")
    L.append("```")
    L += [scrub(f"{clock(t)} {r}", names) for t, r in sess.raw[-40:]]
    L.append("```")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    open(path, "w", encoding="utf-8").write("\n".join(L) + "\n")
    return path


def main():
    args = sys.argv[1:]
    if not args:
        print(__doc__)
        return
    folder = args[0]
    outdir = args[args.index("--out") + 1] if "--out" in args else "triage"
    keep = "--keep-names" in args
    sessions = parse(folder)
    os.makedirs(outdir, exist_ok=True)
    rows = ["| in | player | min | ended | build | rtt max | lost | snaps | guess |", "|---|---|---|---|---|---|---|---|---|"]
    by_key = collections.defaultdict(list)
    crashes = 0
    flights = 0
    for s in sessions:
        w = worst(s)
        rows.append(f"| {clock(s.start)} | {s.key} | {s.minutes() or '?'} | {s.ended} | {s.build or '?'} | {w.get('rtt_ms', '')} | {w.get('lost', '')} | {w.get('snaps', '')} | {classify(s)} |")
        by_key[s.key].append(s)
        flights += write_flights(outdir, s)
        if s.crash or "timed out" in s.ended:
            write_crash(folder, outdir, s, keep)
            crashes += 1
    open(os.path.join(outdir, "index.md"), "w", encoding="utf-8").write(
        f"# sixm sessions ({len(sessions)}), {crashes} with a crash package\n\n" + "\n".join(rows) + "\n")
    os.makedirs(os.path.join(outdir, "users"), exist_ok=True)
    for key, ss in by_key.items():
        L = [f"# player {key}: {len(ss)} sessions", ""]
        for s in ss:
            L.append(f"- {clock(s.start)}  {s.minutes() or '?'} min  build {s.build or '?'}  ended: {s.ended}  worst {worst(s)}")
        open(os.path.join(outdir, "users", f"{key}.md"), "w", encoding="utf-8").write("\n".join(L) + "\n")
    print(f"{len(sessions)} sessions, {len(by_key)} players, {crashes} crash packages, {flights} flight reports in {outdir}")


if __name__ == "__main__":
    main()
