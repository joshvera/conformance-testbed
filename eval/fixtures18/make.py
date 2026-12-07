#!/usr/bin/env python3
"""The addendum's positive fixtures (eval/RULE.md item 18, Freeze): synthetic runs for every
target in two scenarios (eval/fixtures18/a, eval/fixtures18/b), and the fields of the report the
rule gives on them, computed here by hand from closed forms and without `report3c.py`.
`eval/check18.py` runs `report3c.py --addendum --eval eval/fixtures18/X` and compares.

Common: every walk takes 1 s, so T = 10 s; no arm kills any mutant on a held-out seed, so every
control delay is D0 = sum over k < 20 of (1 - p0)^k with p0 = 0.5/41, a witness kill makes
W*+F's delay 1, and a mutant a family kills has delta D0 - 1 (0 where it does not: min(0, 0)).
Each new target has four mutants killed by D60 on base seed 0 only (real, contested).

Scenario a:
- 3c's targets: no real contested mutant. ckpt also has ckpt-005, killed on no seed, triaged
  equivalent, killed by the guards witnesses: real for guards only (per-family correction).
- actions: rare on sweep only (one counting target): insufficient, the 3c verdict.
- guards: rare on hints_v3, ckpt, placement; kills every mutant there. Without hints:
  2(D0 - 1)/5, with: 3(D0 - 1)/6; pass both: stays.
- writes: rare on sweep, defrag, admit; kills nothing; admit overruns: delta 0, fail: moves.
Scenario b:
- Paxos has one real contested mutant (killed by D60 on base seed 0, pair paxos), killed by
  no witness: it enters every family's statistic with 0 (6 targets without hints, 7 with).
- actions: rare on sweep and defrag (both count); kills all of sweep's and one of defrag's
  four: per target D0 - 1 and (D0 - 1)/4, so sweep holds 80% of the positive sum: fails the
  75% cap: moves. (Its interval depends on the bootstrap and is not pinned.)
- guards: rare on hints_v3, ckpt, placement (ckpt, placement count); kills on ckpt and hints
  only: one counted positive without hints, and hints is not counted with it: fail: moves.
- writes: rare on sweep, defrag, admit; kills all on sweep, defrag, admit, but defrag's
  writes generation takes 1000 s, so it overruns T (delta 0 though its witnesses kill):
  2(D0 - 1)/6 and 2(D0 - 1)/7, two counted positives at 50%: pass: stays.
What these do not pin: the bootstrap's and half-splits' draws (constant here except actions
in b), so the stream seed is checked only as the seed each family reports.

Usage: python3 -I eval/fixtures18/make.py   (rewrites both fixture directories)
"""
import json
import shutil
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parent
OLD = {"paxos": ["paxos", "paxos1"], "two_phase": ["two_phase"], "raft": ["raft"],
       "multipaxos": ["multipaxos"]}
NEW = ["hints_v3", "sweep", "defrag", "ckpt", "admit", "placement"]
FAMS = ["actions", "guards", "writes", "conditions"]
SUF = {"d60": "", "d300": "-d300", "w60": "-w60", "s60": "-s60"}
ALL = {1, 2, 3, 4}
SCENARIOS = {
    "a": {
        "rare": {"actions": {"sweep"}, "guards": {"hints_v3", "ckpt", "placement"},
                 "writes": {"sweep", "defrag", "admit"}},
        # family -> target -> mutant numbers its witnesses kill
        "kills": {"guards": {"hints_v3": ALL, "ckpt": ALL | {5}, "placement": ALL}},
        "overrun": {("admit", "writes")},
        "paxos_real": False,
        "equiv": True,
    },
    "b": {
        "rare": {"actions": {"sweep", "defrag"}, "guards": {"hints_v3", "ckpt", "placement"},
                 "writes": {"sweep", "defrag", "admit"}},
        "kills": {"actions": {"sweep": ALL, "defrag": {1}},
                  "guards": {"ckpt": ALL, "hints_v3": ALL},
                  "writes": {"sweep": ALL, "defrag": ALL, "admit": ALL}},
        "overrun": {("defrag", "writes")},
        "paxos_real": True,
        "equiv": False,
    },
}


def jl(path, recs):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(r) + "\n" for r in recs))


def js(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=1) + "\n")


def walks(seeds, killed):
    return [{"kind": "walk", "seed": s, "index": 0, "seconds": 1.0,
             "result": {"outcome": "fail" if s in killed else "pass"}} for s in seeds]


def pair_inputs(D, sc, p, target):
    goals = {f: [f"{p}:{f}:{i}" for i in range(2)] for f in FAMS}
    counts = {g: (5 if target in sc["rare"].get(f, ()) else 100) for f in FAMS for g in goals[f]}
    js(D / "reach" / f"{p}.json", {"strongest_arm": "d60", "w60": "uniform", "counts": {"uniform": counts}})
    fam = []
    for f in FAMS:
        gen = 1000.0 if (target, f) in sc["overrun"] else 0.0
        fam.append({"kind": "family", "family": f, "witnesses": 0 if f == "conditions" else 3,
                    "gen_seconds": gen})
        fam.append({"kind": "family_done", "family": f, "seconds": 0.0})
    for a, s in SUF.items():
        jl(D / "measure" / f"{p}{s}.jsonl", walks(range(1000, 1020), set()) + (fam if a == "d60" else []))
    corpora = [{"name": f"{f}-{i}", "family": f, "walks": [1]} for f in FAMS for i in range(5)]
    js(D / "corpus" / f"{p}.json", {"identical_to_d60": {}, "family_goals": goals, "default": corpora})
    jl(D / "measure" / f"{p}-replay.jsonl",
       [{"kind": "corpus_done", "name": c["name"], "seconds": 0.0} for c in corpora]
       + [{"kind": "family_done", "family": f, "seconds": 0.0} for f in FAMS])


def run_file(path, recs):
    jl(path, recs + [{"kind": "done", "walk_limit": 100}, {"kind": "end", "status": "finished"}])


def mutant_runs(D, p, mid, base, killers, s3=True):
    """base: arm -> base seeds killed; killers: families whose witnesses kill it."""
    for a, s in SUF.items():
        run_file(D / "runs" / f"{p}{s}-base-seeds0-9" / f"{mid}.jsonl", walks(range(10), base.get(a, set())))
        if not s3:
            continue
        extra = []
        if a == "d60":
            extra += [{"kind": "witness", "family": f, "id": f"{f}0", "result": {"outcome": "fail"}}
                      for f in sorted(killers)]
            extra += [{"kind": "corpus", "name": f"{f}-{i}", "killed": False} for f in FAMS for i in range(5)]
        run_file(D / "runs" / f"{p}{s}-seeds0-49" / f"{mid}.jsonl", walks(range(50), set()) + extra)


def build(name):
    sc, D = SCENARIOS[name], ROOT / name
    shutil.rmtree(D, ignore_errors=True)
    every = {a: set(range(10)) for a in ("d60", "d300", "w60")}
    for t, pairs in OLD.items():
        ids = [f"{t}-001"] + ([f"{t}-002"] if t == "paxos" and sc["paxos_real"] else [])
        js(D / "mutants" / f"{t}.json", {"mutants": [{"id": m, "viable": True} for m in ids]})
        for p in pairs:
            pair_inputs(D, sc, p, t)
            mutant_runs(D, p, f"{t}-001", every, set(), s3=False)
            if len(ids) > 1:
                mutant_runs(D, p, "paxos-002", {"d60": {0}} if p == "paxos" else {}, set())
    js(D / "mutants" / "multipaxos-3c.json", {"implementation": ["multipaxos-001"], "spec": []})
    for t in NEW:
        pair_inputs(D, sc, t, t)
        nums = [1, 2, 3, 4] + ([5] if t == "ckpt" and sc["equiv"] else [])
        js(D / "mutants" / f"{t}.json", {"mutants": [{"id": f"{t}-{i:03d}", "viable": True} for i in nums]})
        for i in nums:
            killers = {f for f, by in sc["kills"].items() if i in by.get(t, set())}
            mutant_runs(D, t, f"{t}-{i:03d}", {} if i == 5 else {"d60": {0}}, killers)
    js(D / "triage3c.json", {})
    js(D / "triage18.json", {"ckpt-005": {"verdict": "equivalent"}} if sc["equiv"] else {})


def delay(p, n):
    return (1 - (1 - p) ** n) / p  # the geometric sum, closed form


def expected(name):
    sc = SCENARIOS[name]
    p0 = 0.5 / 41
    base = (["paxos"] if sc["paxos_real"] else []) + ["sweep", "defrag", "ckpt", "admit", "placement"]
    sets = {"without_hints": base, "with_hints": ["hints_v3"] + base}
    if name == "a":
        rows = {"actions": None, "guards": {"hints_v3": 1, "ckpt": 1, "placement": 1}, "writes": {}}
        results = {"actions": "insufficient", "guards": "pass", "writes": "fail"}
        counting = {"actions": ["sweep"], "guards": ["ckpt", "placement"], "writes": ["sweep", "defrag", "admit"]}
        overruns = {"writes": ["admit"]}
    else:
        rows = {"actions": {"sweep": 1, "defrag": 0.25}, "guards": {"ckpt": 1, "hints_v3": 1},
                "writes": {"sweep": 1, "admit": 1}}
        results = {"actions": "fail", "guards": "fail", "writes": "pass"}
        counting = {"actions": ["sweep", "defrag"], "guards": ["ckpt", "placement"], "writes": ["sweep", "defrag", "admit"]}
        overruns = {"writes": ["defrag"]}
    out = {}
    for fam in ("actions", "guards", "writes"):
        e = {"result": results[fam], "counting_targets": counting[fam]}
        if rows[fam] is None:
            out[fam] = e
            continue
        e["corrected_real"] = ["ckpt-005"] if (name == "a" and fam == "guards") else []
        for sname, ts in sets.items():
            r = {}
            for n, key in ((20, "delta"), (5, "delta_N5"), (100, "delta_N100")):
                per = {t: (delay(p0, n) - 1) * rows[fam].get(t, 0) for t in ts}
                per = {t: (v if v else 0.0) for t, v in per.items()}
                r[key] = statistics.mean(per.values())
                if n == 20:
                    r["per_target"] = per
            if not (name == "b" and fam == "actions"):
                r["interval_90"] = [r["delta"], r["delta"]]
                r["noise_floor"] = 0.0
                r["bar"] = 1.0
            r["overruns"] = overruns.get(fam, [])
            r["result"] = results[fam]
            e[sname] = r
        out[fam] = e
    move = {"pass": "stays", "fail": "moves"}
    verdict = {f: move.get(results[f], "stays, marked unproven" if f != "writes" else "moves")
               for f in ("actions", "guards", "writes")}
    return {"B": out, "verdict": {f: {"kills": "unassessed/insufficient", "verdict": v}
                                  for f, v in verdict.items()},
            "equiv_fams": {"ckpt-005": ["guards"]} if name == "a" else {}, "seed": "3c+18:B:"}


if __name__ == "__main__":
    for name in SCENARIOS:
        build(name)
        js(ROOT / name / "expected" / "report18.json", expected(name))
    print("fixtures written")
