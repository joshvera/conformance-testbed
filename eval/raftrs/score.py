#!/usr/bin/env python3
"""Score the raft-rs experiment under eval/raftrs/RULE.md.

    score.py [--arm-a eval/raftrs/arm_a.jsonl] [--runs eval/runs/raftrs]
             [--extra JSON] [--json OUT]

Arm A: one JSON line per mutant from arm_a.py (id, tests, trace_kill). Arms B (guards),
D (default walks) and the other families: `cargo xtask eval run raft-rs` records.

A kill is a failing verdict or a panic. A harness/spock `error` is not a kill, and an error in
a default walk makes D's result on that mutant unknown. `timeout` and `crashed` runs are not
counted (eval/RULE.md, Kill). D's budget against a family g is 10 + extra[g] walks per seed,
seed stopping at its first failing walk.
"""
import argparse
import collections
import json
import pathlib

BASE_WALKS = 10
FAMILIES = ["actions", "guards", "conditions"]
KILL = {"fail", "panic"}


def load_arm_a(path):
    out = {}
    for line in open(path):
        r = json.loads(line)
        out[r["id"]] = r
    return out


def records(path):
    # A test process that dies mid-write leaves a partial record in front of the harness's
    # `end` line (raftrs-125: `{{"detail"...`): read the line from the first `{` that parses.
    for line in open(path):
        for i, c in enumerate(line):
            if c != "{":
                continue
            try:
                yield json.loads(line[i:])
                break
            except json.JSONDecodeError:
                pass


def score_run(path, extra):
    status, walks, wit = None, {}, collections.defaultdict(lambda: {"kill": False, "error": False})
    for r in records(path):
        k = r.get("kind")
        if k == "end":
            status = r["status"]
        elif k == "walk":
            walks.setdefault(r["seed"], []).append((r["index"], r["result"]["outcome"]))
        elif k == "witness":
            o = r["result"]["outcome"]
            w = wit[r["family"]]
            w["kill"] |= o in KILL
            w["error"] |= o == "error"
    d = {}
    for g, n in [("base", 0)] + [(f, extra.get(f, 0)) for f in FAMILIES]:
        limit = BASE_WALKS + n
        kill, unknown = False, False
        for seed, ws in walks.items():
            for idx, o in sorted(ws):
                if idx >= limit:
                    break
                if o in KILL:
                    kill = True
                    break
                if o == "error":
                    unknown = True
                    break
        d[g] = "kill" if kill else ("unknown" if unknown else "pass")
    return status, d, {f: wit[f] for f in FAMILIES}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--arm-a", default="eval/raftrs/arm_a.jsonl")
    ap.add_argument("--runs", default="eval/runs/raftrs")
    # Extra walks per seed for each family, from the clean measure (`cargo xtask eval measure`).
    ap.add_argument("--extra", default='{"actions": 1, "conditions": 12, "guards": 9}')
    ap.add_argument("--json")
    a = ap.parse_args()
    extra = json.loads(a.extra)
    arm = load_arm_a(a.arm_a)
    rows = []
    for p in sorted(pathlib.Path(a.runs).glob("raftrs-*.jsonl")):
        mid = p.stem
        status, d, fam = score_run(p, extra)
        ar = arm.get(mid, {})
        a_tests = ar.get("tests")
        a_kill = a_tests == "fail" or ar.get("trace_kill") is True
        rows.append({
            "id": mid, "status": status, "a_tests": a_tests,
            "a_trace": ar.get("trace_kill"), "A": a_kill,
            "D": d, "fam": {f: fam[f]["kill"] for f in FAMILIES},
            "fam_error": {f: fam[f]["error"] for f in FAMILIES},
        })
    machine = [r for r in rows if "seeded" not in r["id"]]
    fin = [r for r in machine if r["status"] == "finished" and r["a_tests"] not in ("timeout", "unviable", None)]
    B = lambda r: r["fam"]["guards"]
    print(f"machine mutants with runs: {len(machine)}; status:",
          dict(collections.Counter(r["status"] for r in machine)))
    print(f"counted (generated run finished, A not timeout/unviable): {len(fin)}")
    A = [r for r in fin if r["A"]]
    print(f"A kills {len(A)} (tests {sum(r['a_tests']=='fail' for r in fin)}, "
          f"trace-only {sum(r['A'] and r['a_tests']!='fail' for r in fin)})")
    for name, f in [("B guards", B), ("actions", lambda r: r["fam"]["actions"]),
                    ("conditions", lambda r: r["fam"]["conditions"]),
                    ("D base (10 walks/seed)", lambda r: r["D"]["base"] == "kill")]:
        print(f"{name}: kills {sum(map(f, fin))}")
    C = lambda r: r["A"] or B(r)
    print(f"C = A or B: {sum(map(C, fin))}")
    print("pitch: B or C kills that A misses:", [r["id"] for r in fin if B(r) and not r["A"]])
    print("A kills B misses:", sum(r["A"] and not B(r) for r in fin),
          "; A kills D misses:", sum(r["A"] and r["D"]["base"] != "kill" for r in fin))
    print("D kills A misses:", [r["id"] for r in fin if r["D"]["base"] == "kill" and not r["A"]])
    print("survive A and D:", [r["id"] for r in fin if not r["A"] and r["D"]["base"] != "kill"])
    print("3b family vs D (candidates before triage):")
    for f in FAMILIES:
        c = [r["id"] for r in fin if r["fam"][f] and r["D"][f] == "pass"]
        u = [r["id"] for r in fin if r["fam"][f] and r["D"][f] == "unknown"]
        print(f"  {f}: {len(c)} {c}  (D unknown: {u})")
    for r in rows:
        if "seeded" in r["id"]:
            print("seeded", r["id"], "A", r["A"], "D", r["D"]["base"], "fam", r["fam"])
    if a.json:
        json.dump(rows, open(a.json, "w"), indent=1)


if __name__ == "__main__":
    main()
