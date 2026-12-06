#!/usr/bin/env python3
"""Arm A of the raft-rs experiment: raft-rs's own tests, with Specular-style trace validation.

    arm_a.py check TRACE_DIR [--out FILE]

Checks every run the instrumented harness wrote (vendor/raft-rs/harness/src/spock_trace.rs)
against specs/raftrs/raftrs.spock with `spock trace`, the model its .meta.json names. A run
counts only if it is complete (nothing the model can't see happened in the network) and a
behaviour of the model matches all of it; action coverage is counted only from those runs
(Specular's trace-coverage rules: an action is covered when a matched run takes it).
Prints one JSON object: per run its verdict, and the coverage.
"""
import json, os, subprocess, sys, glob

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SPEC = os.path.join(ROOT, "specs/raftrs/raftrs.spock")
ACTIONS = ["State::campaign", "State::beat", "State::propose", "State::transfer",
           "State::deliver", "State::drop"]


def spock():
    return os.environ.get("SPOCK_BIN", "spock")


def check(trace_dir):
    runs = {}
    for meta_path in sorted(glob.glob(os.path.join(trace_dir, "*.meta.json"))):
        name = os.path.basename(meta_path)[: -len(".meta.json")]
        meta = json.load(open(meta_path))
        r = {"test": meta["test"], "model": meta.get("model"), "lines": meta.get("lines", 0)}
        if not meta.get("model"):
            r["verdict"] = "unmodelled"
            r["why"] = meta.get("unmodelled")
        elif meta.get("broken"):
            r["verdict"] = "incomplete"
            r["why"] = meta["broken"]
        else:
            path = os.path.join(trace_dir, name + ".jsonl")
            env = dict(os.environ, SPOCK_VM="1")
            p = subprocess.run([spock(), "trace", SPEC, path, "--model", meta["model"], "--json"],
                               capture_output=True, text=True, env=env)
            try:
                out = json.loads(p.stdout)
            except ValueError:
                out = {"outcome": {"kind": "error", "message": p.stderr[-400:]}}
            kind = out.get("outcome", {}).get("kind")
            r["exit"] = p.returncode
            r["verdict"] = {0: "matches", 14: "rejected", 12: "violated", 13: "violated"}.get(
                p.returncode, "error")
            if r["verdict"] != "matches":
                r["why"] = (out.get("outcome", {}).get("message") or kind or p.stderr[-300:])
                r["at"] = out.get("matched")
            r["actions"] = sorted(set(l["action"] for l in out.get("behavior", []) if l.get("action")))
        runs[name] = r
    accepted = [r for r in runs.values() if r["verdict"] == "matches"]
    covered = sorted(set(a for r in accepted for a in r.get("actions", [])))
    summary = {
        "runs": len(runs),
        "by_verdict": {v: sum(1 for r in runs.values() if r["verdict"] == v)
                       for v in sorted(set(r["verdict"] for r in runs.values()))},
        "accepted_tests": sorted(set(r["test"] for r in accepted)),
        "covered": covered,
        "action_coverage": f"{len([a for a in ACTIONS if a in covered])}/{len(ACTIONS)}",
    }
    return {"summary": summary, "runs": runs}


if __name__ == "__main__":
    if len(sys.argv) < 3 or sys.argv[1] != "check":
        sys.exit(__doc__)
    result = check(sys.argv[2])
    if "--out" in sys.argv:
        json.dump(result, open(sys.argv[sys.argv.index("--out") + 1], "w"), indent=1)
    print(json.dumps(result["summary"], indent=1))
