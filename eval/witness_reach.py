#!/usr/bin/env python3
"""Pre-freeze check for run 3c's reframing: per gated target and family, how many of the
family's witness goals (goals the state-space search reaches on the cover model, which become
witnesses) the calibration walks never reach (eval/reach/T.json, seeds 1000 to 1099).

The cover model can differ from the walk model (Paxos: three_acceptors vs three_ballots), and
goal ids hash the model's name, so goals are matched across models by their description: every
field of the goal's JSON entry except its id, status and traces.

Usage: SPOCK_BIN=... python3 -I eval/witness_reach.py TARGET...
"""
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SPOCK = os.environ.get("SPOCK_BIN", "spock")
sys.path.insert(0, str(ROOT / "eval"))
from reach import GATE, TARGETS  # noqa: E402

FAMILIES = ("guards", "writes", "conditions")
SKIP = {"id", "status", "unreachable", "trace", "witness", "taken", "refused", "input", "inputs", "probe",
        "rows", "complete", "searched_depth", "not_reached_within_budget", "unmet", "pairs"}


def goals(spec, model, extra):
    out = subprocess.run(
        [SPOCK, "check", "--json", "--model", model, "--cover", ",".join(FAMILIES), *extra, spec],
        capture_output=True,
    )
    cov = json.loads(out.stdout)["coverage"]
    res = {}
    for fam in FAMILIES:
        for g in cov.get(fam) or []:
            base = {k: v for k, v in g.items() if k not in SKIP}
            # A conditions entry is one require; its rows are the goals.
            for row in g.get("rows") or [g]:
                desc = dict(base, **{k: v for k, v in row.items() if k not in SKIP}) if row is not g else base
                res[(fam, json.dumps(desc, sort_keys=True))] = (row["id"], row.get("status"))
    return res


def main():
    raft_root = ROOT.parent / "raft-vote-testbed"
    for t in sys.argv[1:]:
        spec, cm, wm = TARGETS[t]
        spec = str(raft_root / spec[5:]) if spec.startswith("RAFT/") else str(ROOT / spec)
        reach = json.loads((ROOT / "eval" / "reach" / f"{t}.json").read_text())
        w60 = reach["w60"]
        arm = reach["strongest_arm"]
        counts = reach["counts"][{"d60": "uniform", "d300": "d300", "w60": w60}[arm]]
        searched = goals(spec, cm, [])
        # The walk model's ids for the same goals: one walk lists every goal, reached or not.
        walk_ids = goals(spec, wm, ["--walk-seed", "1000"])
        out = subprocess.run(
            [SPOCK, "check", "--json", "--model", cm, "--cover", "actions", spec],
            capture_output=True,
        )
        actions = json.loads(out.stdout)["coverage"]["actions"]
        print(f"== {t} (cover {cm}, walk {wm}, W60 = {w60}, strongest arm = {arm})")
        for fam in ("actions",) + FAMILIES:
            if fam == "actions":
                gids = ["action:" + a["action"] for a in actions]
                missing = 0
            else:
                witnesses = [k for k, (_, st) in searched.items() if k[0] == fam and st == "reached"]
                gids, missing = [], 0
                for k in witnesses:
                    if cm == wm:
                        # Same model, same ids: a walk lists only the conditions rows it
                        # planned from what it saw, so match by id against the counts.
                        gids.append(searched[k][0])
                    elif k in walk_ids:
                        gids.append(walk_ids[k][0])
                    else:
                        missing += 1
            zero = sum(1 for g in gids if counts.get(g, 0) == 0)
            rare = sum(1 for g in gids if counts.get(g, 0) < GATE)
            print(
                f"  {fam}: {len(gids) + missing} witness goals; reached by none of the strongest "
                f"arm's 100 walks: {zero}; by fewer than {GATE}: {rare}; no match on the walk "
                f"model: {missing}"
            )


if __name__ == "__main__":
    main()
