#!/usr/bin/env python3
"""Run 3c's question C (eval/RULE.md v4, item 16): list the goals `spock check --cover
actions,guards,writes,conditions` reports unreachable on every model a candidate target uses
(clean specs only), one entry per target and description, into eval/lint/goals.json. The
raters (eval/lint-rubric.md) label these; their labels go to eval/lint/labels.json.

Usage: SPOCK_BIN=... python3 -I eval/lint3c.py [--raft-root ../raft-vote-testbed]
"""
import json
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "eval"))
from reach import SPOCK  # noqa: E402
from witness_reach import SKIP  # noqa: E402

# Every model each candidate uses (its cover and walk models; Paxos's three).
MODELS = {
    "paxos": ("specs/paxos/paxos.spock", ["three_acceptors", "three_ballots", "one_acceptor_walk"]),
    "two_phase": ("specs/two_phase/two_phase.spock", ["three_rms"]),
    "kvs": ("specs/kvs/kvs.spock", ["small"]),
    "inbox": ("specs/inbox/inbox.spock", ["small"]),
    "abp": ("specs/abp/abp.spock", ["small"]),
    "ring": ("specs/ring/ring.spock", ["small"]),
    "circbuf": ("specs/circbuf/circbuf.spock", ["small"]),
    "unrelated": ("specs/unrelated/unrelated.spock", ["small"]),
    "memref": ("specs/memref/memref.spock", ["small"]),
    "multipaxos": ("specs/multipaxos/multipaxos.spock", ["small"]),
    "raft": ("RAFT/specs/raft_vote.spock", ["three"]),
}
FAMILIES = ("guards", "writes", "conditions")


def unreachable(spec, model):
    """description key -> goal entry, for every goal unreachable on `model`."""
    out = subprocess.run(
        [SPOCK, "check", "--json", "--model", model, "--cover", "actions," + ",".join(FAMILIES), spec],
        capture_output=True,
    )
    cov = json.loads(out.stdout)["coverage"]
    res = {}
    for a in cov.get("unreachable") or []:
        name = a if isinstance(a, str) else a.get("action")
        res[("actions", json.dumps({"action": name}))] = {"family": "actions", "action": name}
    for fam in FAMILIES:
        for g in cov.get(fam) or []:
            base = {k: v for k, v in g.items() if k not in SKIP}
            for row in g.get("rows") or [g]:
                if row.get("status") != "unreachable":
                    continue
                desc = dict(base, **{k: v for k, v in row.items() if k not in SKIP}) if row is not g else base
                key = (fam, json.dumps(desc, sort_keys=True))
                res[key] = dict(desc, family=fam, id=row.get("id"))
    return res


def main():
    argv = sys.argv[1:]
    raft_root = ROOT.parent / "raft-vote-testbed"
    if "--raft-root" in argv:
        raft_root = Path(argv[argv.index("--raft-root") + 1]).resolve()
    goals = []
    jobs = []
    for t, (spec, models) in MODELS.items():
        path = raft_root / spec[5:] if spec.startswith("RAFT/") else ROOT / spec
        for m in models:
            jobs.append((t, str(path), m))
    with ThreadPoolExecutor(4) as pool:
        found = dict(zip(jobs, pool.map(lambda j: unreachable(j[1], j[2]), jobs)))
    for t, (spec, models) in MODELS.items():
        path = raft_root / spec[5:] if spec.startswith("RAFT/") else ROOT / spec
        sets = [found[(t, str(path), m)] for m in models]
        every = set(sets[0]).intersection(*sets[1:])
        name = "paxos" if t == "paxos" else t
        impl = json.loads((ROOT / "eval" / "mutants" / f"{name}.json").read_text())["file"]
        impl_root = raft_root if t == "raft" else ROOT
        for key in sorted(every):
            g = sets[0][key]
            goals.append(
                {
                    "target": t,
                    "family": key[0],
                    "goal": g,
                    "spec": str(Path(spec[5:]) if spec.startswith("RAFT/") else Path(spec)),
                    "implementation": impl,
                    "repository": "raft-vote-testbed" if t == "raft" else "conformance-testbed",
                    "models": models,
                }
            )
        print(f"{t}: " + ", ".join(f"{m} {len(s)}" for m, s in zip(models, sets)) + f"; on every model {len(every)}")
        del impl_root
    out = ROOT / "eval" / "lint" / "goals.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    for i, g in enumerate(goals):
        g["n"] = i + 1
    out.write_text(json.dumps(goals, indent=1) + "\n")
    print(f"{len(goals)} goals over {len({g['target'] for g in goals})} targets")


if __name__ == "__main__":
    main()
