"""Summarises the `ev=veh_trace` lines in sixm server logs: how copies of other
players' cars followed them (step 1 of docs/vehicle-replication-system.md).

    python tools/vehtrace.py <server log or folder> [...]

Per role (rider: a car we ride in; watch: a player's car we see; traffic: a
shared traffic car), over every five-second window reported:

- err: the same-tick error, the copy against where the owner's car really was
  at the moment it stood for (m);
- tgt: the sampler's own error at that moment (m): err well above tgt means
  the game's body did not follow a good target;
- behind: how far the shown moment runs behind the newest sample (ms;
  negative = extrapolating), and how often it extrapolated;
- gap: time between this car's samples arriving (ms);
- speed: the copy's actual travel against the owner's speed (m/s).

Also the registry audit (step 2), which should be all zeros: the server's
`object registry:` lines (seat and driver conflicts, states for cars owned by
someone else or no longer registered) and the games' `ev=veh_registry` lines
(one car bound twice, or as both a shared car and a player's car).

Prints only numbers and roles: no player names, keys or addresses.
"""
import os
import re
import statistics
import sys

FIELD = re.compile(r"(\w+)=(-?[\d.]+|\w+)")


AUDIT = ("seat_conflict_states", "driver_conflict_states", "foreign_publish", "unknown_publish")


def all_lines(paths):
    for p in paths:
        names = [os.path.join(p, n) for n in sorted(os.listdir(p))] if os.path.isdir(p) else [p]
        for n in names:
            if os.path.isfile(n) and n.endswith(".log"):
                with open(n, encoding="utf-8", errors="replace") as f:
                    yield from f


def lines(paths):
    return (line for line in all_lines(paths) if "ev=veh_trace" in line)


def audit(paths):
    totals = dict.fromkeys(AUDIT, 0)
    games = {"bound_twice": 0, "object_and_player_car": 0}
    windows = 0
    for line in all_lines(paths):
        if "object registry:" in line:
            windows += 1
            for k in AUDIT:
                m = re.search(k + r": (\d+)", line)
                totals[k] += int(m.group(1)) if m else 0
        elif "ev=veh_registry" in line:
            for k in games:
                m = re.search(k + r"=(\d+)", line)
                games[k] += int(m.group(1)) if m else 0
    print(f"== registry audit over {windows} server windows: " + ", ".join(f"{k}={v}" for k, v in {**totals, **games}.items()))


def q(values, k):
    if not values:
        return float("nan")
    values = sorted(values)
    return values[round((len(values) - 1) * k)]


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 2
    by_role = {}
    for line in lines(sys.argv[1:]):
        f = dict(FIELD.findall(line.split("ev=veh_trace", 1)[1]))
        if int(f.get("scored", "0")) == 0 and int(f.get("ticks", "0")) == 0:
            continue
        w = {k: float(v) for k, v in f.items() if k not in ("role", "car") and re.match(r"-?[\d.]+$", v)}
        w["car"] = f.get("car", "?")  # a number (shared car) or p<id> (a player's car)
        by_role.setdefault(f.get("role", "?"), []).append(w)
    audit(sys.argv[1:])
    if not by_role:
        print("no ev=veh_trace lines")
        return 1
    for role, ws in sorted(by_role.items()):
        moving = [w for w in ws if w.get("owner_mps", 0) >= 2]
        print(f"== {role}: {len(ws)} windows ({len(moving)} moving), {len({w.get('car') for w in ws})} cars")
        for title, pick in (("all", ws), ("moving", moving)):
            if not pick:
                continue
            col = lambda k: [w[k] for w in pick if k in w and w[k] >= 0]
            print(f"  {title:6} err p95 median {q(col('err_p95'), .5):.2f} m, worst window {q(col('err_max'), 1):.2f} m;"
                  f" tgt p95 median {q(col('tgt_p95'), .5):.2f} m")
            print(f"         behind median {q([w['behind_ms_p50'] for w in pick if 'behind_ms_p50' in w], .5):.0f} ms,"
                  f" extrapolating {statistics.fmean(col('extrap_pct')) if col('extrap_pct') else float('nan'):.0f}% of ticks;"
                  f" gap median {q(col('gap_ms_p50'), .5):.0f} ms, p95 {q(col('gap_ms_p95'), .5):.0f} ms, worst {q(col('gap_ms_max'), 1):.0f} ms")
            sp = [(w["actual_mps"], w["owner_mps"]) for w in pick if w.get("actual_mps", -1) >= 0 and w.get("owner_mps", 0) >= 2]
            if sp:
                print(f"         copy travels at {statistics.fmean(a / o for a, o in sp) * 100:.0f}% of the owner's speed on average;"
                      f" rtt median {q(col('rtt_ms'), .5):.0f} ms")
    return 0


if __name__ == "__main__":
    sys.exit(main())
