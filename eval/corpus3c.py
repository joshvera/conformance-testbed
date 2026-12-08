#!/usr/bin/env python3
"""Build run 3c's saved corpora R (eval/RULE.md v4, item 14) into eval/corpus/T.json.

For each family and each 20-seed slice of W*'s calibration walks (1000-1019, ..., 1080-1099),
R is built greedily: while some family goal not yet in R is reached by a walk of the slice,
take the goal reached by the fewest walks of the slice (ties: lowest goal id) and add the
lowest-seed walk of the slice that reaches it, stopping when the next walk would push R's
replay time (walks x t_walk(W*)) past T/2, T = 10 x t_walk(D60). W* is the target's strongest
arm (eval/reach/T.json); t_walk is the median walk time in its frozen measure
(eval/measure/T{,-d300,-w60}.jsonl).

Family goals are the family's witness goals (what its `--cover` search reaches on the cover
model; for actions, every action that search reaches), matched to the walk model's goals by
description as in eval/witness_reach.py. A walk reaches a goal as in eval/reach.py.

With --spec-mutants ID,..., R is rebuilt per wrong model instead (item 14): the frozen spec
mutant applied to a copy of the spec, its own family goals and 100 walks (W*'s steps and the
clean spec's frozen weights), replay time still walks x t_walk(W*). Results go under
`by_mutant` and the clean corpora are kept.

Usage: SPOCK_BIN=... python3 -I eval/corpus3c.py TARGET... [--raft-root ../raft-vote-testbed]
       [--spec-mutants ID,ID,...]
"""
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "eval"))
from reach import SEEDS, SPOCK, TARGETS, short_circuit, walk_goals  # noqa: E402
from witness_reach import goals  # noqa: E402

FAMILIES = ("actions", "guards", "writes", "conditions")
SLICES = [list(SEEDS)[i : i + 20] for i in range(0, 100, 20)]
SUFFIX = {"d60": "", "d300": "-d300", "w60": "-w60"}


def t_walk(t, arm):
    path = ROOT / "eval" / "measure" / f"{t}{SUFFIX[arm]}.jsonl"
    secs = [
        r["seconds"]
        for r in map(json.loads, path.read_text().splitlines())
        if r.get("kind") == "walk" and "seconds" in r
    ]
    if not secs:
        sys.exit(f"{path}: no walks; run `cargo xtask eval measure` for the freeze first")
    return statistics.median(secs)


def goal_map(spec, cm, wm):
    """Cover-model goal id -> walk-model goal id, for every goal matched by description."""
    searched = goals(spec, cm, [])
    walk_ids = searched if cm == wm else goals(spec, wm, [])
    return {gid: walk_ids[k][0] for k, (gid, _) in searched.items() if k in walk_ids}


def family_goals(spec, cm, wm):
    """Per family, the witness goals as walk-model goal ids."""
    out = subprocess.run(
        [SPOCK, "check", "--json", "--model", cm, "--cover", "actions", spec], capture_output=True
    )
    res = {"actions": sorted("action:" + a["action"] for a in json.loads(out.stdout)["coverage"]["actions"])}
    searched = goals(spec, cm, [])
    walk_ids = searched if cm == wm else goals(spec, wm, [])
    for fam in FAMILIES[1:]:
        ids = []
        for k, (gid, st) in searched.items():
            if k[0] != fam or st != "reached":
                continue
            if cm == wm:
                ids.append(gid)
            elif k in walk_ids:
                ids.append(walk_ids[k][0])
        res[fam] = sorted(set(ids))
    return res


def greedy(fam_goals, walks, max_walks):
    """R for one slice: `walks` maps seed -> set of goals it reaches."""
    r, covered = [], set()
    goals = set(fam_goals)
    while True:
        reach = {
            g: [s for s in sorted(walks) if g in walks[s]] for g in goals - covered
        }
        reach = {g: ss for g, ss in reach.items() if ss}
        if not reach:
            break
        g = min(reach, key=lambda g: (len(reach[g]), g))
        if len(r) + 1 > max_walks:
            break
        seed = reach[g][0]
        r.append(seed)
        covered |= walks[seed] & goals
    return r, len(covered & goals)


def walks_of(spec, wm, steps, weights, sc):
    with ThreadPoolExecutor(os.cpu_count()) as pool:
        return dict(
            zip(SEEDS, pool.map(lambda s: walk_goals(spec, wm, s, steps, weights, sc), SEEDS))
        )


def build(t, spec, cm, wm, steps, weights, max_walks):
    fam_goals = family_goals(spec, cm, wm)
    sc = short_circuit(spec, wm)
    per_walk = walks_of(spec, wm, steps, weights, sc)
    corpora = []
    for fam in FAMILIES:
        for i, sl in enumerate(SLICES):
            walks = {s: per_walk[s] for s in sl}
            r, covered = greedy(fam_goals[fam], walks, max_walks)
            reachable = set(fam_goals[fam]) & set().union(*walks.values())
            corpora.append(
                {
                    "name": f"{fam}/R{i + 1}",
                    "family": fam,
                    "slice": [sl[0], sl[-1]],
                    "walks": r,
                    "goals": len(fam_goals[fam]),
                    "goals_in_slice": len(reachable),
                    "goals_covered": covered,
                }
            )
    return corpora, {str(s): sorted(g) for s, g in per_walk.items()}, fam_goals


def identical(spec, wm, scheme):
    """Whether an arm's 100 clean calibration walks are step-for-step D60's (item 4)."""
    def trace(seed, steps, weights):
        args = [SPOCK, "walk", "--json", "--model", wm, "--seed", str(seed), "--steps", str(steps)]
        for a, n in sorted(weights.items()):
            args += ["--weight", f"{a}={n}"]
        return json.loads(subprocess.run([*args, spec], capture_output=True).stdout).get("trace")

    return all(
        trace(s, 60, {}) == trace(s, scheme["steps"], scheme["weights"]) for s in SEEDS
    )


def apply_diff(spec, diff, tmp):
    """A copy of `spec`'s directory under `tmp` with the frozen diff applied; the copy's spec."""
    spec = Path(spec)
    rel = None
    for line in diff.splitlines():
        if line.startswith("+++ b/"):
            rel = line[6:].strip()
            break
    if rel is None:
        sys.exit("a spec mutant's diff names no file")
    root = Path(str(spec)[: -len(rel)]) if str(spec).endswith(rel) else None
    if root is None:
        sys.exit(f"the diff's file {rel} is not {spec}")
    dst = Path(tmp) / rel
    shutil.copytree(spec.parent, dst.parent)
    subprocess.run(["patch", "-s", "-p1", "-d", tmp], input=diff.encode(), check=True)
    return str(dst)


def main():
    argv = sys.argv[1:]
    raft_root = ROOT.parent / "raft-vote-testbed"
    spec_mutants = None
    if "--raft-root" in argv:
        i = argv.index("--raft-root")
        raft_root = Path(argv[i + 1]).resolve()
        del argv[i : i + 2]
    if "--spec-mutants" in argv:
        i = argv.index("--spec-mutants")
        spec_mutants = [m for m in argv[i + 1].split(",") if m]
        del argv[i : i + 2]
    for t in argv:
        spec, cm, wm = TARGETS[t]
        spec = str(raft_root / spec[5:]) if spec.startswith("RAFT/") else str(ROOT / spec)
        reach = json.loads((ROOT / "eval" / "reach" / f"{t}.json").read_text())
        arm = reach["strongest_arm"]
        scheme = {"d60": "uniform", "d300": "d300", "w60": reach["w60"]}[arm]
        steps = reach["schemes"][scheme]["steps"]
        weights = reach["schemes"][scheme]["weights"]
        tw, td60 = t_walk(t, arm), t_walk(t, "d60")
        T = 10 * td60
        max_walks = int((T / 2) // tw)
        out = ROOT / "eval" / "corpus" / f"{t}.json"
        out.parent.mkdir(parents=True, exist_ok=True)
        if spec_mutants is None:
            corpora, per_walk, fam_goals = build(t, spec, cm, wm, steps, weights, max_walks)
            prior = json.loads(out.read_text()) if out.exists() else {}
            res = {
                "target": t,
                "arm": arm,
                "scheme": scheme,
                "steps": steps,
                "weights": weights,
                "t_walk": tw,
                "t_walk_d60": td60,
                "T": T,
                "max_walks": max_walks,
                "default": corpora,
                "goal_map": goal_map(spec, cm, wm),
                "family_goals": fam_goals,
                "identical_to_d60": {
                    "d300": identical(spec, wm, reach["schemes"]["d300"]),
                    "w60": identical(spec, wm, reach["schemes"][reach["w60"]]),
                },
                "by_mutant": prior.get("by_mutant", {}),
                "by_mutant_reach": prior.get("by_mutant_reach", {}),
            }
            (ROOT / "eval" / "corpus" / f"{t}-walks.json").write_text(
                json.dumps(per_walk, indent=0, sort_keys=True) + "\n"
            )
        else:
            res = json.loads(out.read_text())
            frozen = json.loads(
                (ROOT / "eval" / "mutants" / f"{'paxos' if t == 'paxos1' else t}-spec.json").read_text()
            )
            by_id = {m["id"]: m for m in frozen["mutants"]}
            res.setdefault("by_mutant_reach", {})
            for mid in spec_mutants:
                with tempfile.TemporaryDirectory() as tmp:
                    wrong = apply_diff(spec, by_id[mid]["change"]["diff"], tmp)
                    corpora, _, _ = build(t, wrong, cm, wm, steps, weights, max_walks)
                    # The reach and luck labels' walks (item 4): 100 walks of the wrong model
                    # in each arm.
                    sc = short_circuit(wrong, wm)
                    counts = {}
                    for name in ("uniform", "d300", reach["w60"]):
                        sch = reach["schemes"][name]
                        c = {}
                        for gs in walks_of(wrong, wm, sch["steps"], sch["weights"], sc).values():
                            for g in gs:
                                c[g] = c.get(g, 0) + 1
                        counts[name] = c
                    res["by_mutant_reach"][mid] = {"counts": counts, "goal_map": goal_map(wrong, cm, wm)}
                res["by_mutant"][mid] = corpora
                print(f"{t} {mid}: " + ", ".join(f"{c['name']}={len(c['walks'])}" for c in corpora))
        out.write_text(json.dumps(res, indent=1, sort_keys=True) + "\n")
        if spec_mutants is None:
            print(
                f"{t}: W*={arm} ({scheme}), t_walk {tw:.3f}s, T {T:.2f}s, R at most {max_walks} walks: "
                + ", ".join(f"{c['name']}={c['walks']}" for c in res["default"])
            )


if __name__ == "__main__":
    main()
