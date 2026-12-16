"""Offline only: copy a stopped server's legacy stores; never edit the originals."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import tempfile

MAX = 2**53 - 1


def require(ok, message):
    if not ok:
        raise ValueError(message)


def amount(n):
    require(type(n) in (int, float) and 0 <= n <= MAX and int(n) == n,
            "Invalid legacy whole amount")
    return int(n)


def packed(value):
    return json.dumps(value, allow_nan=False, separators=(",", ":"),
                      sort_keys=True, ensure_ascii=False).encode("utf-8")


def array(value):
    if value == {}:
        return []
    require(isinstance(value, list), "Expected a legacy list")
    return value


def map_slots(value, flag):
    pairs = enumerate(value, 1) if isinstance(value, list) else value.items()
    result = {}
    for key, item in pairs:
        if item is None:
            continue
        require(str(key) in ("1", "2", "3"), "Unexpected daily slot")
        if flag:
            require(type(item) is bool, "Invalid daily flag")
        result[str(key)] = item if flag else amount(item)
    return result


def convert(data):
    people = {}
    stage = {}

    def person(owner):
        require(isinstance(owner, str) and 0 < len(owner) <= 256, "Invalid player key")
        return people.setdefault(owner, dict(owner=owner, cash=0, xp=0,
                                              daily={}, cars=[], nick="?"))

    jobs, garage, progress = (data[k] for k in ("jobs", "garage", "progress"))
    for key, value in jobs.items():
        if key.startswith("wallet:"):
            person(key[7:])["cash"] = amount(value)
        elif key == "points":
            stage[key] = array(value)
    for key, value in garage.items():
        if key.startswith("cars:"):
            cars = array(value)
            require(len(cars) <= 10, "Garage too large")
            names = set()
            for car in cars:
                require(all(isinstance(car.get(f), str) and car[f] for f in ("model", "name"))
                        and car["name"] not in names, "Invalid or duplicate car")
                names.add(car["name"])
                car["paid"] = amount(car.get("paid", 0))
            person(key[5:])["cars"] = cars
        elif key == "dealers":
            stage[key] = array(value)
    for key, value in progress.items():
        if key.startswith("p:"):
            p = person(key[2:])
            p["xp"] = amount(value.get("xp", 0))
            daily = {k: amount(value[k]) for k in ("streak", "last_all", "day") if k in value}
            for f in ("counts", "done"):
                daily[f] = map_slots(value.get(f, {}), f == "done")
            p["daily"] = daily
    for key, entry in (progress.get("top") or {}).items():
        p = person(key)
        if "p:" + key not in progress:
            p["xp"] = amount(entry["xp"])
        p["nick"] = entry["name"]
        require(isinstance(p["nick"], str), "Bad leaderboard name")
    stage["legacy_count"] = len(people)
    for i, key in enumerate(sorted(people), 1):
        require(len(packed(people[key])) < 900_000, "Owner exceeds transaction budget")
        stage["legacy:" + str(i)] = people[key]
    stage["legacy_id"] = hashlib.sha256(packed(stage)).hexdigest()
    require(len(packed(stage)) <= 3_900_000, "Stage exceeds the store budget; do not start")
    return stage


def stage_stores(resources, backup, empty=()):
    dest = resources / "online" / "store.json"
    require(not dest.exists(), "Online store already exists")
    require(not backup.resolve().is_relative_to(resources.resolve()), "Keep backup outside resources")
    contents = {}
    for name in ("jobs", "garage", "progress"):
        path = resources / name / "store.json"
        if name in empty:
            require(not path.exists(), "Cannot omit a present legacy store")
            continue
        require(path.is_file(), f"Missing {name} store; use --empty {name} only if genuinely unused")
        contents[name] = path.read_bytes()
    data = {k: json.loads(contents.get(k, b"{}")) for k in ("jobs", "garage", "progress")}
    result = convert(data)
    dest.parent.mkdir(exist_ok=True)
    backup.mkdir(mode=0o700, exist_ok=False)
    for name, payload in contents.items():
        (backup / (name + ".json")).write_bytes(payload)
    # Atomic, no-clobber publish on the same filesystem. Never replace an
    # online store created after validation, even during a concurrent start.
    with tempfile.NamedTemporaryFile(dir=dest.parent, delete=False) as f:
        tmp = Path(f.name)
        f.write(packed(result))
        f.flush()
        os.fsync(f.fileno())
    try:
        os.link(tmp, dest)
    finally:
        tmp.unlink()
    return result["legacy_count"]


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("resources", type=Path)
    cli.add_argument("backup", type=Path)
    cli.add_argument("--empty", action="append", default=[], choices=["jobs", "garage", "progress"])
    args = cli.parse_args()
    print("Accounts staged:", stage_stores(args.resources, args.backup, args.empty))
