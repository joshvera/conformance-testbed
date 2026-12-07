#!/usr/bin/env python3
"""Summarise one target's admission test (eval/RULE.md item 18, Clean measure) from
eval/clean18/T{,-d300,-w60,-s60}.jsonl into eval/clean18/T.json: the commit it ran at, the arms
that walked seeds 0 to 49, whether actions, guards and writes generated, and every false alarm."""
import json
import subprocess
import sys
from pathlib import Path

EVAL = Path(__file__).resolve().parent


def main(f):
    alarms, arms, families = [], [], False
    for a, suf in (("d60", ""), ("d300", "-d300"), ("w60", "-w60"), ("s60", "-s60")):
        path = EVAL / "clean18" / f"{f}{suf}.jsonl"
        recs = [json.loads(ln) for ln in path.read_text().splitlines() if ln.strip()] if path.exists() else []
        if {r["seed"] for r in recs if r.get("kind") == "walk"} == set(range(50)):
            arms.append(a)
        for r in recs:
            k = r.get("kind")
            if (k in ("witness", "walk") and r["result"]["outcome"] != "pass") or (k == "family" and "error" in r):
                alarms.append(r)
        if a == "d60":
            fams = {r["family"] for r in recs if r.get("kind") == "family" and "error" not in r}
            families = {"actions", "guards", "writes"} <= fams
    head = subprocess.run(["git", "-C", str(EVAL), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    out = {"commit": head, "arms": arms, "families": families, "alarms": alarms}
    (EVAL / "clean18" / f"{f}.json").write_text(json.dumps(out, indent=1) + "\n")
    print(f, "arms", arms, "families", families, "alarms", len(alarms))


if __name__ == "__main__":
    main(sys.argv[1])
