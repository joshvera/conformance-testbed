#!/usr/bin/env python3
"""Run 3c's reach table and reach gate (eval/RULE.md v4, items 2 and 4).

For each target, each walk scheme runs 100 clean walks (seeds 1000 to 1099) and counts, per
family goal, how many of them reach it (`spock check --cover ... --walk-seed`). Writes
eval/reach/T.json with the counts, the W60 scheme chosen (largest minimum over the goals any
scheme reaches, then largest sum, then first listed), the strongest arm, and the gate.

Usage: SPOCK_BIN=... [REACH_OUT=DIR WEIGHTS_OUT=DIR] python3 -I eval/reach.py TARGET... [--raft-root ../raft-vote-testbed]
"""
import json
import math
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPOCK = os.environ.get("SPOCK_BIN", "spock")
SEEDS = range(1000, 1100)
CAP = 12
GATE = 30
FAMILIES = "guards,writes,conditions"
TARGETS = {
    "paxos": ("specs/paxos/paxos.spock", "three_acceptors", "three_ballots"),
    "paxos1": ("specs/paxos/paxos.spock", "one_acceptor_walk", "one_acceptor_walk"),
    "two_phase": ("specs/two_phase/two_phase.spock", "three_rms", "three_rms"),
    "kvs": ("specs/kvs/kvs.spock", "small", "small"),
    "inbox": ("specs/inbox/inbox.spock", "small", "small"),
    "abp": ("specs/abp/abp.spock", "small", "small"),
    "ring": ("specs/ring/ring.spock", "small", "small"),
    "circbuf": ("specs/circbuf/circbuf.spock", "small", "small"),
    "unrelated": ("specs/unrelated/unrelated.spock", "small", "small"),
    "memref": ("specs/memref/memref.spock", "small", "small"),
    "multipaxos": ("specs/multipaxos/multipaxos.spock", "small", "small"),
    "lsm": ("specs/lsm/lsm.spock", "small", "small"),
    "locks": ("specs/locks/locks.spock", "small", "small"),
    "admit_small": ("specs/admit/admit.spock", "small", "small"),
    "admit": ("specs/admit/admit.spock", "deep", "deep"),
    "ebr": ("eval/targets/specs/ebr.spock", "small", "small"),
    "ebr_deep": ("eval/targets/specs/ebr.spock", "deep", "deep"),
    "locks_deep": ("specs/locks/locks.spock", "deep", "deep"),
    "buddy": ("eval/targets/specs/buddy.spock", "small", "small"),
    "hints": ("specs/hints/hints.spock", "small", "small"),
    "hints_v3": ("specs/hints/hints.spock", "small", "small"),
    "sweep": ("specs/sweep/sweep.spock", "small", "small"),
    "defrag": ("specs/defrag/defrag.spock", "small", "small"),
    "ckpt": ("specs/ckpt/ckpt.spock", "small", "small"),
    "placement": ("specs/placement/placement.spock", "small", "small"),
    "raft": ("RAFT/specs/raft_vote.spock", "three", "three"),
}


def check(spec, model, args):
    out = subprocess.run(
        [SPOCK, "check", "--json", "--model", model, *args, spec], capture_output=True
    )
    return json.loads(out.stdout)


def short_circuit(spec, model):
    """The ids of the guard goals whose search on `model` reaches only the short-circuit form
    (the unique-cause one is unreachable): there the family's goal is the short-circuit one."""
    cov = check(spec, model, ["--cover", "guards"])["coverage"]
    return {g["id"] for g in cov.get("guards") or [] if g.get("form") == "short_circuit"}


def walk_goals(spec, model, seed, steps, weights, sc):
    """The goal ids (and action names) one walk reaches. A guard's two forms share the
    require's id; a walk's short-circuit hit counts only where it is the family's goal (`sc`)."""
    args = ["--cover", FAMILIES, "--walk-seed", str(seed), "--walk-steps", str(steps)]
    for a, n in sorted(weights.items()):
        args += ["--walk-weight", f"{a}={n}"]
    cov = check(spec, model, args)["coverage"]
    reached = {"action:" + a["action"] for a in cov.get("actions", [])}
    for fam in ("guards", "writes", "conditions"):
        for g in cov.get(fam) or []:
            # A conditions entry is one require; its rows are the goals.
            for row in g.get("rows") or [g]:
                if row.get("status") == "reached":
                    if row.get("form") == "short_circuit" and row["id"] not in sc:
                        continue
                    reached.add(row["id"])
    return reached


def walk_actions(spec, model, seed, steps, weights):
    args = ["walk", "--json", "--model", model, "--seed", str(seed), "--steps", str(steps)]
    for a, n in sorted(weights.items()):
        args += ["--weight", f"{a}={n}"]
    v = json.loads(subprocess.run([SPOCK, *args, spec], capture_output=True).stdout)
    return [s["action"] for s in v.get("trace", []) if s.get("action")]


def inverse(spec, model, actions, weights):
    taken = {a: 0 for a in actions}
    for seed in SEEDS:
        for a in walk_actions(spec, model, seed, 60, weights):
            taken[a] = taken.get(a, 0) + 1
    most = max(taken.values()) if taken else 0
    return {a: CAP if n == 0 else min(CAP, math.ceil(most / n)) for a, n in taken.items()}


def schemes(spec, cover_model, walk_model):
    cov = check(spec, cover_model, ["--cover", "actions"])["coverage"]
    actions = sorted({a["action"] for a in cov["actions"]} | set(cov.get("unreachable", [])))
    inv = inverse(spec, walk_model, actions, {})
    it = inv
    for _ in range(2):
        it = inverse(spec, walk_model, actions, it)
    # Goal path: weight 12 on every action of every actions-cover case reaching an action that
    # uniform walks take in fewer than 10 of the 100 walks.
    walks_with = {a: 0 for a in actions}
    for seed in SEEDS:
        for a in set(walk_actions(spec, walk_model, seed, 60, {})):
            walks_with[a] = walks_with.get(a, 0) + 1
    rare = [a for a in actions if walks_with.get(a, 0) < 10]
    gp = {a: 1 for a in actions}
    for w in cov["actions"]:
        if w["action"] in rare:
            for st in w["trace"][1:]:
                if st.get("action"):
                    gp[st["action"]] = CAP
    return {
        "uniform": (60, {}),
        "inverse": (60, inv),
        "iterated": (60, it),
        "goal_path": (60, gp),
        "d300": (300, {}),
    }, rare


def score(counts, universe):
    vals = [counts.get(g, 0) for g in universe]
    return (min(vals) if vals else 0, sum(vals))


def main():
    argv = sys.argv[1:]
    raft_root = ROOT.parent / "raft-vote-testbed"
    if "--raft-root" in argv:
        i = argv.index("--raft-root")
        raft_root = Path(argv[i + 1]).resolve()
        del argv[i : i + 2]
    # Targets proposed for later rounds keep their tables apart (REACH_OUT=eval/targets/reach).
    out_dir = ROOT / os.environ.get("REACH_OUT", "eval/reach")
    out_dir.mkdir(parents=True, exist_ok=True)
    for t in argv:
        spec, cm, wm = TARGETS[t]
        spec = str(raft_root / spec[5:]) if spec.startswith("RAFT/") else str(ROOT / spec)
        sch, rare = schemes(spec, cm, wm)
        sc = short_circuit(spec, wm)
        counts = {}
        for name, (steps, weights) in sch.items():
            c = {}
            with ThreadPoolExecutor(os.cpu_count()) as pool:
                for reached in pool.map(
                    lambda s: walk_goals(spec, wm, s, steps, weights, sc), SEEDS
                ):
                    for g in reached:
                        c[g] = c.get(g, 0) + 1
            counts[name] = c
        universe = sorted(set().union(*[set(c) for c in counts.values()]))
        scores = {n: score(c, universe) for n, c in counts.items()}
        w60 = max(["uniform", "inverse", "iterated", "goal_path"], key=lambda n: scores[n])
        arms = {"d60": scores["uniform"], "d300": scores["d300"], "w60": scores[w60]}
        strongest = max(arms, key=lambda a: arms[a])
        weakest_goals = sorted(
            universe, key=lambda g: counts[{"d60": "uniform", "d300": "d300", "w60": w60}[strongest]].get(g, 0)
        )[:5]
        res = {
            "target": t,
            "rare_actions": rare,
            "schemes": {n: {"steps": s, "weights": w} for n, (s, w) in sch.items()},
            "goals_reached_by_any_scheme": len(universe),
            "scores": {n: {"min": m, "sum": s} for n, (m, s) in scores.items()},
            "w60": w60,
            "strongest_arm": strongest,
            "gate_min": arms[strongest][0],
            "passes_gate": arms[strongest][0] < GATE,
            "weakest_goals": {
                g: counts[{"d60": "uniform", "d300": "d300", "w60": w60}[strongest]].get(g, 0)
                for g in weakest_goals
            },
            "counts": counts,
        }
        # W60's weights, read by `cargo xtask eval run --arm w60` (empty: uniform).
        wdir = ROOT / os.environ.get("WEIGHTS_OUT", "eval/weights")
        wdir.mkdir(parents=True, exist_ok=True)
        (wdir / f"{t}.json").write_text(json.dumps(sch[w60][1], indent=2, sort_keys=True) + "\n")
        (out_dir / f"{t}.json").write_text(json.dumps(res, indent=1, sort_keys=True) + "\n")
        print(
            f"{t}: {len(universe)} goals; w60={w60}; strongest={strongest} "
            f"min={arms[strongest][0]} -> {'PASSES' if res['passes_gate'] else 'fails'} gate; "
            f"scores={ {n: s for n, s in scores.items()} }"
        )


if __name__ == "__main__":
    main()
