#!/usr/bin/env python3
"""Replays one walk per seeded redb fault and cache size, and asserts what the campaign saw.

usage: check_faults.py [--jobs J] [--only fault,...]

Each row of faults.tsv names a fault (`REDB_FAULT`, `-` for none), redb's cache size, a seed,
and what the committed campaign output (runs/) recorded for that walk: its verdict (`pass`,
`state`, `ops`, `reads`, `refused`; see run.py `classify`), the trace line it failed at, and the
number of `Disk.io` and `Disk.reads` operations the driver recorded. The walk is replayed with
run.py's `run` and every one of the three must match: a fault that is no longer caught, is
caught elsewhere, or a driver that records different operations, fails the check. Needs
`$SPOCK_BIN` and the replay test binary, as run.py does. Exits 1 if any row fails.
"""
import argparse
import concurrent.futures as cf
import csv
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import run  # noqa: E402

STEPS = 60


def rows():
    with open(os.path.join(HERE, "faults.tsv"), newline="") as f:
        return list(csv.DictReader((l for l in f if not l.startswith("#")), delimiter="\t"))


def replay(row):
    fault = None if row["fault"] == "-" else row["fault"]
    cache = int(row["cache"]) if row["cache"] else None
    r = run.run("walk", int(row["seed"]), 1, STEPS, fault, cache)
    if len(r["walks"]) != 1:
        return row, None, (r["panic"] or "")[-800:]
    return row, r["walks"][0], None


def mismatches(row, walk):
    line = None if row["line"] == "-" else int(row["line"])
    want = {"verdict": row["verdict"], "line": line, "ops": int(row["ops"])}
    return [f"{k}: expected {v}, got {walk[k]}" for k, v in want.items() if walk[k] != v]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    todo = rows()
    if a.only:
        keep = set(a.only.split(","))
        todo = [r for r in todo if r["fault"] in keep]
    failed = 0
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        for row, walk, panic in ex.map(replay, todo):
            name = f"{row['fault']:24} cache={row['cache'] or 'default':7} seed={row['seed']}"
            why = [f"no walk result: {panic}"] if walk is None else mismatches(row, walk)
            print(("FAIL " if why else "ok   ") + name + f"  {row['verdict']} at line {row['line']}"
                  + "".join(f"\n       {w}" for w in why))
            failed += bool(why)
    print(f"{len(todo) - failed} of {len(todo)} rows hold")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
