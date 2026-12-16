#!/usr/bin/env python3
"""W60's goal-path scheme (spock/crates/spock/src/w60.rs, scheme 4), rebuilt for the spock that
reads raftrs.spock's interface dialect, which has no default walk.

Weight 12 on every action of the search's shortest behavior to each action that fewer than 10
of 100 uniform calibration walks (seeds 1000 to 1099, 60 steps) of the walk model take; weight
1 on the others. Prints the `--weight ACTION=12 ...` arguments.

usage: goalpath.py SPOCK SPEC WALK_MODEL COVER_MODEL BUDGET
"""
import json
import subprocess
import sys

spock, spec, walk_model, cover_model, budget = sys.argv[1:6]

cover = subprocess.run(
    [spock, "check", "--cover", "guards", "--model", cover_model, "--max-distinct", budget, "--json", spec],
    capture_output=True, text=True)
report = json.loads(cover.stdout)
witness = {w["action"]: [s["action"] for s in w.get("trace", []) if s.get("action")]
           for w in report["coverage"]["actions"]}

taken = {a: 0 for a in witness}
for seed in range(1000, 1100):
    out = subprocess.run(
        [spock, "walk", "--json", "--model", walk_model, "--seed", str(seed), "--steps", "60", spec],
        capture_output=True, text=True)
    walk = json.loads(out.stdout)
    for action in {s["action"] for s in walk["trace"] if s.get("action")}:
        if action in taken:
            taken[action] += 1

heavy = set()
rare = []
for action, n in sorted(taken.items()):
    if n < 10:
        rare.append(f"{action}:{n}")
        heavy.update(witness[action])
print(f"rare {rare}", file=sys.stderr)
print(f"heavy {sorted(heavy)}", file=sys.stderr)
print(" ".join(f"--weight {a}=12" for a in sorted(heavy)))
