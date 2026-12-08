#!/usr/bin/env python3
"""Summarise `lw.py arms` output: per arm, the hard goals' hits per walk and per 1,000 steps,
and the goals uniform walks reach often that an arm loses.

Usage: SPOCK_BIN=... summary.py SPEC MODEL OUT.json
The hard goals are the writes goals of `tick`'s roll branch: ROLL is the goal on `open`
(reached in every roll state), STRICT the goal on `seq` (a roll state with seq != 0).
"""
import json
import os
import subprocess
import sys

SPOCK = os.environ.get("SPOCK_BIN", "spock")
spec, model, out = sys.argv[1:4]
cov = json.loads(subprocess.run(
    [SPOCK, "check", "--json", "--model", model, "--cover", "guards,writes,conditions",
     "--walk-seed", "1", "--walk-steps", "1", spec], capture_output=True).stdout)["coverage"]
label = {}
for fam in ("guards", "writes", "conditions"):
    for g in cov.get(fam) or []:
        for row in g.get("rows") or [g]:
            what = g.get("condition") or g.get("expression") or ""
            label[row["id"]] = (f"{fam}:{g['action'].split('::')[-1]}:L{g['at']['line']}"
                                f"c{g['at']['column']}:{what[:30]}:{g.get('with', g.get('form', ''))}")
tick = sorted((g for g in cov["writes"] if g["action"] == "State::tick"),
              key=lambda g: (g["at"]["column"], g["with"]))
ROLL = next(g["id"] for g in tick if g["with"] == "old value kept" and g["at"]["column"] == 34)
STRICT = next(g["id"] for g in tick if g["with"] == "old value kept" and g["at"]["column"] == 42)
res = json.load(open(out))
print(f"ROLL = {ROLL} ({label[ROLL]}); STRICT = {STRICT} ({label[STRICT]})")
print(f"{'arm':58} {'walks':>6} {'roll':>6} {'%':>6} {'/1k st':>7} {'strict':>6} {'%':>6} {'/1k st':>7}")
for arm, v in res.items():
    n, st, c = v["walks"], v["steps"], v["counts"]
    r, s = c.get(ROLL, 0), c.get(STRICT, 0)
    print(f"{arm[:58]:58} {n:6} {r:6} {100*r/n:6.2f} {1000*r/st:7.3f} {s:6} {100*s/n:6.2f} {1000*s/st:7.3f}")
if "d60" in res:
    base = res["d60"]["counts"]; n0 = res["d60"]["walks"]
    common = [g for g in base if base[g] >= 0.3 * n0 and g in label]  # family goals only
    for arm, v in res.items():
        lost = [g for g in common if v["counts"].get(g, 0) < 0.25 * v["walks"]]
        if lost:
            print(f"{arm}: goals uniform reaches in >= 30% that fall under 25%: "
                  + ", ".join(f"{label.get(g, g)} {v['counts'].get(g, 0)}" for g in lost))
