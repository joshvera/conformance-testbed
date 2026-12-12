#!/usr/bin/env python3
"""Score the JetStream campaign (PREREG.md, amendment 1): per run, the monitor's first
violation, NATS's own signals (healthz, logs), and gold (lost acked writes, final divergence).

usage: report.py CAMPAIGN_DIR  -> markdown on stdout, CAMPAIGN_DIR/results.json
"""
import glob
import json
import os
import re
import sys

SIGNAL = re.compile(r"corrupt|checksum|lost|truncat|mismatch|rebuild|inconsisten", re.I)
NOISE = re.compile(r"Error trying to connect to route|Stream state outdated, last block has additional entries")


def log_signals(d):
    hits = []
    for p in sorted(glob.glob(os.path.join(d, "n*.log"))):
        for line in open(p, errors="replace"):
            if NOISE.search(line):
                continue
            if "[ERR]" in line or SIGNAL.search(line):
                hits.append(f"{os.path.basename(p)}: {line.strip()[30:150]}")
    return hits


def run_report(d):
    ev = [json.loads(l) for l in open(os.path.join(d, "events.jsonl"))]
    starts = [e["t"] for e in ev if e["kind"] == "start"]
    unhealthy = [e for e in ev if e["kind"] == "unhealthy" and e["t"] > max(s for s in starts if s <= e["t"]) + 30]
    acked = {json.loads(l)["p"] for l in open(os.path.join(d, "acked.jsonl"))}
    read = json.load(open(os.path.join(d, "read.json"))) if os.path.exists(os.path.join(d, "read.json")) else {}
    final = json.load(open(os.path.join(d, "final.json")))
    states = {json.dumps(v, sort_keys=True) for v in final.values()}
    m = json.load(open(os.path.join(d, "monitor.json")))
    logs = log_signals(d)
    return {"flips": sum(e["kind"] == "flip" for e in ev), "kills": sum(e["kind"] == "kill" for e in ev),
            "acked": len(acked), "lost_acked": len(acked - set(read)), "read": len(read),
            "final_diverged": len(states) > 1, "final": final,
            "monitor": m["violation"] and m["violation"]["t"], "monitor_kind": m["violation"] and m["violation"]["kind"],
            "monitor_counts": m["violations"],
            "healthz_late": len(unhealthy), "log_signals": len(logs), "log_examples": logs[:3],
            "gold_error": [e for e in ev if e["kind"] == "gold_error"]}


def main():
    out = sys.argv[1]
    rows = {os.path.basename(d): run_report(d) for d in sorted(glob.glob(os.path.join(out, "*")))
            if os.path.isdir(d) and os.path.exists(os.path.join(d, "monitor.json"))}
    json.dump(rows, open(os.path.join(out, "results.json"), "w"), indent=1)
    print("| run | kills | flips | acked | lost acked | diverged at end | monitor first (s, kind) | monitor violations (hole/loss) | healthz late | log signals |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    for n, r in rows.items():
        c = r["monitor_counts"]
        print(f"| {n} | {r['kills']} | {r['flips']} | {r['acked']} | {r['lost_acked']} | {r['final_diverged']} "
              f"| {r['monitor']} {r['monitor_kind'] or ''} | {c['hole']}/{c['loss']} | {r['healthz_late']} | {r['log_signals']} |")
    for arm in "ABC":
        g = [r for n, r in rows.items() if n.startswith(arm + "-")]
        if not g:
            continue
        print(f"\n{arm}: {len(g)} runs; monitor fired {sum(r['monitor'] is not None for r in g)}; "
              f"gold loss {sum(r['lost_acked'] > 0 for r in g)}; diverged {sum(r['final_diverged'] for r in g)}; "
              f"healthz late {sum(r['healthz_late'] > 0 for r in g)}; log signals {sum(r['log_signals'] > 0 for r in g)}")


if __name__ == "__main__":
    main()
