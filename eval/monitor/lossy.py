#!/usr/bin/env python3
"""Replay campaign logs through a simulated production log pipeline and re-run the monitors.

Each node's events.jsonl is copied with, independently per line (never the `begin` lines,
which a shipper sends at connect): drop with probability DROP, an extra copy with probability
DUP, and a swap with the next line with probability SWAP. The monitors then judge the copy.
This asks two questions of the experiment's catches: does a lossy pipeline make the lattice
monitors raise false alarms (it should not: loss only removes evidence), and how much of the
detection and of the ordered keys survives.

usage: lossy.py CAMPAIGN_DIR OUT_DIR  -> markdown on stdout, OUT_DIR/lossy.json
"""
import glob
import json
import os
import random
import shutil
import subprocess
import sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
# (name, drop, dup, swap): production-shaped settings, from a clean pipe to a bad day.
PIPES = [("perfect", 0, 0, 0), ("dup1%+swap1%", 0, 0.01, 0.01), ("drop0.1%", 0.001, 0, 0),
         ("drop1%", 0.01, 0, 0), ("drop1%+dup1%+swap1%", 0.01, 0.01, 0.01), ("drop5%", 0.05, 0, 0)]
# Catches that are bugs (RESULTS.md), and the property that caught each.
REAL = {"apply_uncommitted": "applied_agree", "append_twice_stale": "applied_agree"}


def degrade(src, dst, drop, dup, swap, rng):
    lines = open(src, errors="replace").read().splitlines()
    out = []
    for line in lines:
        if '"kind":"begin"' in line:
            out.append(line)
            continue
        if rng.random() < drop:
            continue
        out.append(line)
        if rng.random() < dup:
            out.append(line)
    i = 0
    while i + 1 < len(out):
        if '"kind":"begin"' not in out[i] and '"kind":"begin"' not in out[i + 1] and rng.random() < swap:
            out[i], out[i + 1] = out[i + 1], out[i]
            i += 2
        else:
            i += 1
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    with open(dst, "w") as f:
        f.write("\n".join(out) + "\n")


def main():
    camp, outdir = sys.argv[1], sys.argv[2]
    runs = sorted(d for d in glob.glob(os.path.join(camp, "*-*")) if os.path.isdir(d))
    names = {os.path.basename(d).rsplit("-", 1)[0] for d in runs}
    keep = [d for d in runs if os.path.basename(d).rsplit("-", 1)[0] in set(REAL) | {"clean"}]
    res = defaultdict(lambda: defaultdict(lambda: {"runs": 0, "caught": 0, "alarms": 0, "judged": 0, "gap": 0}))
    for pipe, drop, dup, swap in PIPES:
        for d in keep:
            name, seed = os.path.basename(d).rsplit("-", 1)
            rng = random.Random(f"{pipe}/{name}/{seed}")
            t = os.path.join(outdir, pipe, os.path.basename(d))
            shutil.rmtree(t, ignore_errors=True)
            for ev in glob.glob(os.path.join(d, "n*", "events.jsonl")):
                node = os.path.basename(os.path.dirname(ev))
                degrade(ev, os.path.join(t, node, "events.jsonl"), drop, dup, swap, rng)
            m = json.loads(subprocess.run([sys.executable, os.path.join(HERE, "monitors.py"), t],
                                          capture_output=True, text=True, check=True).stdout)
            props = {v["property"] for v in m["violations"]}
            # The commit part of load_not_older is not a safety property (RESULTS.md).
            alarms = {v["property"] for v in m["violations"]
                      if not (v["property"] == "load_not_older" and v["detail"]["older"] == ["commit"])}
            r = res[pipe][name]
            r["runs"] += 1
            r["caught"] += REAL.get(name) in props
            r["alarms"] += bool(alarms)
            r["judged"] += m["restarts"]["judged"]
            r["gap"] += m["restarts"]["gap"]
    rows = ["| pipeline | clean false alarms | clean restarts judged | " +
            " | ".join(f"{n} caught" for n in REAL) + " |", "|---" * (3 + len(REAL)) + "|"]
    for pipe, *_ in PIPES:
        c = res[pipe]["clean"]
        share = c["judged"] / max(1, c["judged"] + c["gap"])
        rows.append(f"| {pipe} | {c['alarms']} of {c['runs']} | {c['judged']} of {c['judged'] + c['gap']} ({share:.0%}) | " +
                    " | ".join(f"{res[pipe][n]['caught']} of {res[pipe][n]['runs']}" for n in REAL) + " |")
    json.dump({p: dict(v) for p, v in res.items()}, open(os.path.join(outdir, "lossy.json"), "w"), indent=1)
    print("\n".join(rows))


if __name__ == "__main__":
    main()
