"""Experiment M of eval/sizes/PREREG.md: the shipped and matrix arms from the per-size runs.

A seed of an instance kills at walk index i when its walk i fails (3c's kill: a failing
verdict or a panic; an error is not a kill). An arm gives each instance a share of walks per
seed; the arm kills on a seed when some instance kills within its share.

    python3 -I eval/sizes/analyze.py > eval/sizes/RESULT.json
"""

import json
import statistics
import sys
from pathlib import Path

RUNS = Path(__file__).resolve().parent.parent / "runs"
SEEDS = range(10)

# (runs directory, label): every instance of a target.
INSTANCES = {
    "paxos": {
        1: "paxos1-w60-base-seeds0-9-at-one_acceptor_walk",
        2: "paxos-w60-base-seeds0-9-at-two_acceptors_walk",
        3: "paxos-w60-base-seeds0-9-at-three_ballots",
        4: "paxos-w60-base-seeds0-9-at-four_acceptors_walk",
    },
    "raft": {n: f"raft-w60-base-seeds0-9-at-{w}" for n, w in
             [(1, "one"), (2, "two"), (3, "three"), (4, "four"), (5, "five")]},
}

ARMS = {
    "shipped": {"paxos": {1: 10, 3: 10}, "raft": {3: 10}},
    "matrix": {"paxos": {1: 5, 2: 5, 3: 5, 4: 5}, "raft": {n: 2 for n in range(1, 6)}},
}

QUORUM = ["paxos-019", "raft-052", "raft-077", "raft-078"]


def first_kills(path):
    """Seed -> first failing walk index (None: no kill in the walks run), or None if the
    mutant didn't finish."""
    recs = [json.loads(l) for l in path.read_text().splitlines() if l.strip()]
    end = [r for r in recs if r.get("kind") == "end"]
    if not end or end[-1]["status"] != "finished":
        return None, recs
    out = {s: None for s in SEEDS}
    for r in recs:
        if r.get("kind") != "walk":
            continue
        res = r["result"]
        killed = res["outcome"] in ("fail", "panic")
        if killed and (out[r["seed"]] is None or r["index"] < out[r["seed"]]):
            out[r["seed"]] = r["index"]
    return out, recs


def main():
    result = {"targets": {}}
    for target, insts in INSTANCES.items():
        mutants = sorted({p.stem for d in insts.values() for p in (RUNS / d).glob("*.jsonl")})
        per = {}
        times = {n: [] for n in insts}
        for m in mutants:
            row = {}
            for n, d in insts.items():
                p = RUNS / d / f"{m}.jsonl"
                if not p.exists():
                    row[n] = "missing"
                    continue
                fk, recs = first_kills(p)
                row[n] = fk if fk is not None else "not finished"
                times[n] += [r["seconds"] for r in recs if r.get("kind") == "walk"]
            per[m] = row
        arms = {}
        for arm, shares in ARMS.items():
            share = shares[target]
            kills = {}
            for m, row in per.items():
                if any(not isinstance(row.get(n), dict) for n in share):
                    continue
                kills[m] = sum(
                    any(row[n][s] is not None and row[n][s] < k for n, k in share.items())
                    for s in SEEDS
                )
            arms[arm] = kills
        common = sorted(set(arms["shipped"]) & set(arms["matrix"]))
        sh, mx = arms["shipped"], arms["matrix"]
        regress = [m for m in common if sh[m] >= 5 and mx[m] < 5]
        new = [m for m in common if mx[m] > 0 and sh[m] == 0]
        result["targets"][target] = {
            "mutants_compared": len(common),
            "seed_kills": {"shipped": sum(sh[m] for m in common),
                           "matrix": sum(mx[m] for m in common)},
            "killed_any_seed": {"shipped": sum(sh[m] > 0 for m in common),
                                "matrix": sum(mx[m] > 0 for m in common)},
            "regressions": {m: [sh[m], mx[m]] for m in regress},
            "new_kills": {m: [sh[m], mx[m]] for m in new},
            "lost_any": {m: [sh[m], mx[m]] for m in common if sh[m] > mx[m]},
            "gained_any": {m: [sh[m], mx[m]] for m in common if mx[m] > sh[m]},
            "quorum": {m: [sh.get(m), mx.get(m)] for m in QUORUM if m in per},
            "per_size_seed_kills": {m: {n: (sum(v is not None for v in r[n].values())
                                            if isinstance(r[n], dict) else r[n])
                                        for n in insts} for m, r in per.items()},
            "median_walk_seconds": {n: (round(statistics.median(t), 4) if t else None)
                                    for n, t in times.items()},
            "not_compared": sorted(set(per) - set(common)),
        }
    q = {m: v for t in result["targets"].values() for m, v in t["quorum"].items()}
    c1 = sum(1 for m in QUORUM if m in q and q[m][1] is not None and q[m][1] >= 5)
    c2 = all(not t["regressions"] for t in result["targets"].values())
    c3 = all(t["seed_kills"]["matrix"] >= t["seed_kills"]["shipped"]
             for t in result["targets"].values())
    result["decision"] = {
        "quorum_killed_on_5_of_10": c1,
        "1_at_least_3_of_4": c1 >= 3,
        "2_no_regression": c2,
        "3_seed_kills_not_lower": c3,
        "adopt_as_default_walk_candidate": c1 >= 3 and c2 and c3,
    }
    json.dump(result, sys.stdout, indent=1, sort_keys=True)
    print()


if __name__ == "__main__":
    main()
