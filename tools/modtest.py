"""Operator only: python tools/modtest.py --loopback (offline Cargo cache required)."""
import argparse
import collections
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
REQUIRED = {"cleanup", "leave", "timers", "store", "invalid-model", "invalid-json",
            "json", "weapon-route", "weapon-grant", "page", "invalid-page", "teleport", "waypoint"}
REQUIRED.update(f"{phase}-{key}" for phase in ("late", "changed", "apart", "back")
                for key in ("peer", "car", "chat"))


def report(lines, status):
    rows = {}
    for line in lines:
        line = line.removeprefix("test modtest ... ")
        if not line.startswith("modtest "):
            continue
        fields = line.strip().split(maxsplit=3)
        if (len(fields) != 4 or fields[1] not in ("PASS", "FAIL", "SKIP")
                or fields[2] in rows):
            status = 1
            continue
        _, tag, name, why = fields
        rows[name] = tag, why
    for missing in sorted(REQUIRED - rows.keys()):
        rows[missing] = "FAIL", "no result"
    if status:
        rows["runner"] = "FAIL", "malformed report or fixture did not complete"
    return rows


def self_test():
    good = [f"modtest PASS {key} ok" for key in REQUIRED]
    assert report(good, 0).keys() == REQUIRED
    assert report(["test modtest ... " + good[0], *good[1:]], 0).keys() == REQUIRED
    assert report([], 0)["cleanup"][0] == "FAIL"
    assert "runner" in report(good + good, 0)
    assert "runner" in report(good, 1)
    assert report(["modtest SKIP page unavailable"], 0)["page"][0] == "SKIP"
    assert report(["modtest FAIL store wrong value"], 0)["store"][0] == "FAIL"


def main():
    args = argparse.ArgumentParser(description=__doc__)
    mode = args.add_mutually_exclusive_group(required=True)
    mode.add_argument("--loopback", action="store_true")
    mode.add_argument("--self-test", action="store_true")
    opts = args.parse_args()
    if opts.self_test:
        self_test()
        print("modtest PASS parser complete, missing, duplicate, skipped and failed reports")
        print("modtest TOTAL 1 0 0")
        return 0
    env = dict(os.environ, SIXM_MODTEST="loopback")
    try:
        run = subprocess.run(
            ["cargo", "test", "--offline", "--locked", "-p", "sixm-server",
             "--test", "modtest", "--", "--ignored", "--nocapture", "--test-threads=1"],
            cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True, errors="replace", check=False)
        rows = report(run.stdout.splitlines(), run.returncode)
    except OSError:
        rows = {"runner": ("FAIL", "cannot run Cargo")}
    totals = collections.Counter()
    for name, (tag, why) in rows.items():
        print(f"modtest {tag} {name} {why}")
        totals[tag] += 1
    print("modtest TOTAL", totals["PASS"], totals["FAIL"], totals["SKIP"])
    return int(bool(totals["FAIL"]))


if __name__ == "__main__":
    sys.exit(main())
