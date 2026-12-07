#!/usr/bin/env python3
"""Write results/runs.csv.gz from an rfd0019 output directory: one row per lane run.

    python3 scripts/runs_csv.py /tmp/bank-out results/runs.csv.gz

`failure` is empty for a run that passed, else, from trace.json:
  refused_enabled  a refused probe the model enables (a failed --strict verdict)
  mismatch_lane    a lane line no order matches
  mismatch_barrier the barrier line (line 2 of `last`) no order matches
  mismatch_probe   a taken probe's line (line 3 on of `last`) no order matches
Replays (`replay-*`) write no run.json and are left out.
"""
import csv, glob, gzip, json, os, sys

out_dir, dest = sys.argv[1], sys.argv[2]
rows = []
for f in sorted(glob.glob(os.path.join(out_dir, "runs", "*", "run.json"))):
    d = os.path.dirname(f)
    name = os.path.basename(d)
    r = json.load(open(f))
    t = r["truth"]
    ex = r["trace"]["exit"]
    kind = ""
    if ex == 14:
        o = json.load(open(os.path.join(d, "trace.json")))["outcome"]
        if o.get("refused", {}).get("verdict") == "failed":
            kind = "refused_enabled"
        elif o.get("log") == "last":
            kind = "mismatch_barrier" if o["line"] <= 2 else "mismatch_probe"
        else:
            kind = "mismatch_lane"
    rows.append([name.split("-")[0], name.split("-")[1], r["bug"], r["driver_bug"], name, ex,
                 kind, t["edges"], t["wrong_edges"], int(t["bug_manifested"]), t["holds_unmet"]])
with gzip.open(dest, "wt") as g:
    w = csv.writer(g)
    w.writerow(["workload", "k", "store_bug", "driver_bug", "run", "trace_exit", "failure",
                "edges", "wrong_edges", "bug_showed", "holds_unmet"])
    w.writerows(rows)
print(len(rows), "runs")
