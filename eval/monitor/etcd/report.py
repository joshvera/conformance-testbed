#!/usr/bin/env python3
"""Score the etcd campaign (PREREG.md): per run, the monitor's first violation, etcd's own
corruption check (alarms polled by run.py, and the members' logs), and the delays from the
first restart after a kill that interrupted a defrag.

The baseline is read from the logs here rather than from run.py's own grep, which also matched
etcd's routine "corruption check" info lines. A detection is: a CORRUPT alarm, or a log line
whose message says the check found a mismatch or inconsistency.

usage: report.py CAMPAIGN_DIR  -> markdown on stdout, CAMPAIGN_DIR/results.json
"""
import datetime
import glob
import json
import os
import re
import subprocess
import sys

HIT = re.compile(r"inconsisten|mismatch|corrupted", re.I)


def wall(ts):
    return datetime.datetime.fromisoformat(ts.replace("Z", "+00:00")).timestamp()


def run_report(d):
    ev = [json.loads(l) for l in open(os.path.join(d, "events.jsonl"))]
    filled = next(e for e in ev if e["kind"] == "filled")
    # run.py resets its clock after the fill: t=0 is the first start + the fill's time.
    first_running = None
    with open(os.path.join(d, "m1.log"), errors="replace") as f:
        for line in f:
            try:
                first_running = wall(json.loads(line)["ts"])
                break
            except (ValueError, KeyError):
                continue
    t0 = first_running + filled["t"]
    kills = [e for e in ev if e["kind"] == "kill"]
    interrupted = [e for e in kills if e.get("defrag_done") is False]
    starts = [e for e in ev if e["kind"] == "start" and e["t"] > 0 and e is not ev[0]]
    first_bad_restart = None
    for k in interrupted:
        after = [s for s in starts if s["member"] == k["member"] and s["t"] > k["t"]]
        if after:
            first_bad_restart = after[0]["t"]
            break
    alarms = [e for e in ev if e["kind"] == "alarm" and "CORRUPT" in json.dumps(e)]
    base_t = alarms[0]["t"] if alarms else None
    base_how = "alarm" if alarms else None
    for p in sorted(glob.glob(os.path.join(d, "m*.log"))):
        with open(p, errors="replace") as f:
            for line in f:
                try:
                    j = json.loads(line)
                except ValueError:
                    continue
                msg = j.get("msg", "")
                if j.get("level") in ("warn", "error", "fatal", "panic") and HIT.search(msg + json.dumps(j)):
                    t = wall(j["ts"]) - t0
                    if t > 0 and (base_t is None or t < base_t):
                        base_t, base_how = round(t, 2), f"{os.path.basename(p)}: {msg[:80]}"
                    break
    m = json.load(open(os.path.join(d, "monitor.json")))
    v = m["violation"]
    # Post hoc (RESULTS.md): the same monitor allowing a one-entry torn status read.
    here = os.path.dirname(os.path.abspath(__file__))
    v1 = json.loads(subprocess.run([sys.executable, os.path.join(here, "monitor.py"), d, "--slack", "1"],
                                   capture_output=True, text=True, check=True).stdout)["violation"]
    # Post hoc anchor: the last restart before the first detection by either check. A kill
    # shortly after a defrag returns triggers the bug too, so "mid-defrag" undercounts.
    first = min(t for t in (v1 and v1["t"], base_t) if t is not None) if (v1 or base_t) else None
    anchor = max((s["t"] for s in starts if first is not None and s["t"] < first), default=None)
    return {"kills": len(kills), "kills_mid_defrag": len(interrupted),
            "first_bad_restart": first_bad_restart, "anchor_restart": anchor,
            "monitor": v["t"] if v else None, "monitor_slack1": v1["t"] if v1 else None,
            "excess": v and excess(v), "baseline": base_t, "baseline_how": base_how,
            "samples": m["samples"]}


def excess(v):
    """How far the violating pair is outside the bound, in revisions."""
    side, j, lo_j, hi_j = v["against"][:4]
    i, r = v["applied"], v["revision"]
    if side == "below":
        return max(lo_j - r, (r - lo_j) - (i - j))
    if side == "above":
        return max(r - hi_j, (hi_j - r) - (j - i))
    return hi_j - lo_j


def main():
    out = sys.argv[1]
    rows = {}
    for d in sorted(glob.glob(os.path.join(out, "*"))):
        if os.path.exists(os.path.join(d, "monitor.json")):
            rows[os.path.basename(d)] = run_report(d)
    json.dump(rows, open(os.path.join(out, "results.json"), "w"), indent=1)
    print("| run | kills (mid-defrag) | last restart before detection (s) | monitor, prereg (s) | excess | monitor, slack 1 (s) | etcd check (s) | etcd check via |")
    print("|---|---|---|---|---|---|---|---|")
    for n, r in rows.items():
        print(f"| {n} | {r['kills']} ({r['kills_mid_defrag']}) | {r['anchor_restart']} | {r['monitor']} | {r['excess']} "
              f"| {r['monitor_slack1']} | {r['baseline']} | {r['baseline_how']} |")
    for group in ("3.5.5-", "3.5.6-", "3.5.5-clean-"):
        g = {n: r for n, r in rows.items() if n.startswith(group) and (group != "3.5.5-" or "clean" not in n)}
        fired = sum(r["monitor"] is not None for r in g.values())
        fired1 = sum(r["monitor_slack1"] is not None for r in g.values())
        base = sum(r["baseline"] is not None for r in g.values())
        print(f"\n{group.rstrip('-')}: {len(g)} runs, monitor fired in {fired} (slack 1: {fired1}), etcd's check in {base}")


if __name__ == "__main__":
    main()
