#!/usr/bin/env python3
"""How deep do `spock walk`s of the raft-rs model get? (Fable review of the Spock gap
proposals, Gap 3.) For each configuration, 10 seeds x 10 walks as the eval seeds them, and
the share of walks that reach each milestone in at least one state.

    reach.py SPOCK SPEC MODEL [--steps 60,300] [--weights 'deliver=6,...;...']
"""
import argparse
import collections
import json
import os
import subprocess

MILESTONES = ["leader", "commit", "commit>1", "reject_append", "timeout_now", "vote_commit", "two_leaders"]


def walk(spock, spec, model, seed, steps, weights):
    cmd = [spock, "walk", spec, "--model", model, "--seed", str(seed), "--steps", str(steps), "--json"]
    for w in weights:
        cmd += ["--weight", w]
    out = subprocess.run(cmd, capture_output=True, text=True, env={**os.environ, "SPOCK_VM": "1"})
    return json.loads(out.stdout)


def reached(w):
    got, acts = set(), collections.Counter()
    for t in w["trace"]:
        if t["action"]:
            acts[t["action"].split("::")[-1]] += 1
        st = t["state"]
        nodes = dict((k, v) for k, v in st["node"])
        leaders = [v for v in nodes.values() if v["role"] == "Leader"]
        if leaders:
            got.add("leader")
        if len({v["term"] for v in leaders}) < len(leaders) or len(leaders) > 1:
            got.add("two_leaders")
        if any(v["commit"] > 0 for v in nodes.values()):
            got.add("commit")
        if any(v["commit"] > 1 for v in nodes.values()):
            got.add("commit>1")
        for m in st["net"]:
            if m["kind"] == "MsgAppendResponse" and m["reject"]:
                got.add("reject_append")
            if m["kind"] == "MsgTimeoutNow":
                got.add("timeout_now")
            if m["kind"] in ("MsgRequestVote", "MsgRequestPreVote") and m["commit"] > 0:
                got.add("vote_commit")
    return got, acts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("spock")
    ap.add_argument("spec")
    ap.add_argument("model")
    ap.add_argument("--steps", default="60,300")
    ap.add_argument("--weights", default="", help="configs separated by ';', each a comma list ACTION=N")
    a = ap.parse_args()
    configs = [[]] + [c.split(",") for c in a.weights.split(";") if c]
    print("steps weights " + " ".join(MILESTONES) + "  actions%")
    for steps in [int(s) for s in a.steps.split(",")]:
        for ws in configs:
            hits, acts = collections.Counter(), collections.Counter()
            for seed in range(10):
                for k in range(10):
                    got, ac = reached(walk(a.spock, a.spec, a.model, seed * 1000000 + k, steps, ws))
                    hits.update(got)
                    acts.update(ac)
            tot = sum(acts.values()) or 1
            mix = " ".join(f"{k}:{100*v//tot}" for k, v in acts.most_common())
            print(steps, ",".join(ws) or "uniform", " ".join(str(hits[m]) for m in MILESTONES), " ", mix, flush=True)


if __name__ == "__main__":
    main()
