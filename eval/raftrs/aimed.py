#!/usr/bin/env python3
"""Aimed walks against raft-rs mutants (eval/raftrs/aimed/README.md).

  aimed.py resolve                       # clean code: cases.json -> resolved.json, all must pass
  aimed.py check [--ids raftrs-360,...] [--all-cases]
                                         # each mutant: patch, build, replay its cases

Prints one line per (mutant, case) and writes eval/raftrs/aimed/results.json. Needs SPOCK_BIN.
A case kills a mutant when it fails, crashes, or errors under the mutant (it passes clean).
"""
import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DIR = ROOT / "eval/raftrs/aimed"
MUTANTS = ROOT / "eval/mutants/raftrs.json"


def cargo(env_extra):
    env = dict(os.environ, SPOCK_VM="1", CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS="true", **env_extra)
    cmd = ["cargo", "test", "-q", "--release", "-p", "raftrs-driver", "--test", "aimed", "--",
           "--ignored", "--nocapture"]
    return subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True)


def lines(p):
    return [l.removeprefix("AIMED ").split(" ", 1) for l in (p.stdout + p.stderr).splitlines()
            if l.startswith("AIMED ")]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["resolve", "check"])
    ap.add_argument("--ids", help="mutants to check (default: every case's targets)")
    ap.add_argument("--all-cases", action="store_true",
                    help="replay every case on each mutant, not only the cases aimed at it")
    a = ap.parse_args()
    if a.mode == "resolve":
        p = cargo({"AIMED": "resolve"})
        for name, v in lines(p):
            print(name, v)
        if p.returncode:
            print(p.stdout[-3000:], p.stderr[-3000:])
        sys.exit(p.returncode)
    resolved = json.loads((DIR / "resolved.json").read_text())
    ids = a.ids.split(",") if a.ids else sorted({t for c in resolved for t in c["targets"]})
    mutants = {m["id"]: m for m in json.loads(MUTANTS.read_text())["mutants"]}
    out = DIR / "results.json"
    results = json.loads(out.read_text()) if out.exists() else {}
    for i in ids:
        m = mutants[i]
        src = ROOT / m["change"]["diff"].splitlines()[0].removeprefix("--- ").strip()
        orig = src.read_text()
        try:
            p = subprocess.run(["patch", "-s", "-p0", "--no-backup-if-mismatch", str(src)],
                               input=m["change"]["diff"], text=True, capture_output=True, cwd=ROOT)
            if p.returncode:
                results[i] = {"patch_failed": p.stdout + p.stderr}
                continue
            p = cargo({"AIMED": "check"} if a.all_cases else {"AIMED": "check", "AIMED_IDS": i})
            got = {name: v for name, v in lines(p)}
            if not got:
                got = {"(build)": "unviable or no output: " + (p.stdout + p.stderr)[-800:]}
            results[i] = got
        finally:
            src.write_text(orig)
        for name, v in results[i].items():
            print(f"{i} {name}: {v[:300]}", flush=True)
    out.write_text(json.dumps(results, indent=1, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
