#!/usr/bin/env python3
"""Summarize a campaign (campaign.sh) against PREREG.md's decision rule.

Per fault: runs where a monitor fired (and which properties), runs with a raft-rs panic
(baseline a), and the F0014 driven-walk result for the same name (baseline b, uniform or
weighted walks). Clean: false alarms and the share of restarts judged vs undetermined.

usage: report.py OUT [TESTBED_ROOT]  -> markdown on stdout, results.json beside OUT
"""
import glob
import json
import os
import sys
from collections import defaultdict


def main():
    out = sys.argv[1]
    root = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(__file__), "..", "..")
    walks = {}
    for f in ("faults.json", "faults_weighted.json"):
        p = os.path.join(root, "eval/raftrs/effects", f)
        for name, r in json.load(open(p))["summary"]["by_fault"].items():
            walks[name] = walks.get(name, False) or r["caught"]
    rows = defaultdict(lambda: {"runs": 0, "monitor": 0, "panic": 0, "props": defaultdict(int),
                                "judged": 0, "gap": 0, "kills": 0})
    for d in sorted(glob.glob(os.path.join(out, "*-*"))):
        m = os.path.join(d, "monitors.json")
        if not os.path.exists(m):
            continue
        name = os.path.basename(d).rsplit("-", 1)[0]
        r = json.load(open(m))
        run = json.load(open(os.path.join(d, "run.json")))
        row = rows[name]
        row["runs"] += 1
        row["kills"] += run["kills"]
        props = {v["property"] for v in r["violations"]}
        if props:
            row["monitor"] += 1
        for p in props:
            row["props"][p] += 1
        if r["panic_count"]:
            row["panic"] += 1
        row["judged"] += r["restarts"]["judged"]
        row["gap"] += r["restarts"]["gap"]
    lines = ["| fault | runs | monitor fired | properties (runs) | raft-rs panic (a) | driven walks (b) | new |",
             "|---|---|---|---|---|---|---|"]
    new = []
    for name, row in sorted(rows.items(), key=lambda kv: (kv[0] != "clean", kv[0])):
        b = walks.get(name)
        bs = "n/a" if b is None else ("caught" if b else "missed")
        is_new = name != "clean" and row["monitor"] >= 3 and row["panic"] == 0 and b is not True
        if is_new:
            new.append(name)
        props = ", ".join(f"{p} ({n})" for p, n in sorted(row["props"].items()))
        lines.append(f"| {name} | {row['runs']} | {row['monitor']} | {props} | {row['panic']} | {bs} | {'yes' if is_new else ''} |")
    clean = rows.get("clean", {})
    judged, gap = clean.get("judged", 0), clean.get("gap", 0)
    summary = {
        "false_alarm_runs": clean.get("monitor", 0),
        "clean_runs": clean.get("runs", 0),
        "clean_restarts_judged": judged,
        "clean_restarts_undetermined": gap,
        "new_catches": new,
        "new_catches_no_walk_baseline": [n for n in new if walks.get(n) is None],
    }
    json.dump({"summary": summary, "rows": {k: {**v, "props": dict(v["props"])} for k, v in rows.items()}},
              open(os.path.join(out, "results.json"), "w"), indent=1)
    print("\n".join(lines))
    print()
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
