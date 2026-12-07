#!/usr/bin/env python3
"""The addendum's positive fixture (eval/RULE.md item 18, Freeze): synthetic runs for every
target, and the report the rule gives on them, computed here by hand from closed forms and
without `report3c.py`. `eval/check18.py` runs `report3c.py --addendum --eval eval/fixtures18`
and compares the result with expected/report18.json.

The scenario (every walk takes 1 s, so T = 10 s; no arm kills any mutant on a held-out seed):
- 3c's targets: one mutant each, killed by every arm on every base seed (not contested), and
  no rare goals.
- Each new target: four mutants killed by D60 on base seed 0 only (real, contested). ckpt also
  has ckpt-005, killed on no seed and triaged equivalent, which the guards witnesses kill:
  real for guards only (the per-family correction).
- Rare goals: actions on sweep only (one counting target: insufficient); guards on hints_v3,
  ckpt and placement (counting: ckpt and placement; hints is not counted); writes on sweep,
  defrag and admit (all count).
- Witness kills: guards kills every mutant on hints_v3, ckpt and placement and nothing
  elsewhere; actions and writes kill nothing. Writes generation on admit takes 1000 s, so its
  fill overruns T there (delta 0).
So every control delay is D0 = sum over k < 20 of (1 - p0)^k with p0 = 0.5/41 (no kill in 40
seeds), a guards kill makes W*+F's delay 1, and a target where guards kills has delta D0 - 1;
elsewhere delta is min(0, D0 - D0) = 0. Bootstrap draws and half-splits change nothing.
- guards without hints: (D0 - 1) on ckpt and placement, 0 on sweep, defrag and admit: delta =
  2(D0 - 1)/5; with hints: 3(D0 - 1)/6. Both pass (bar 1, two counted positives at 50% and
  33% of the positive sum): guards stays.
- writes: no kill anywhere (p_F = 0 throughout), admit overruns: delta 0, fail: writes moves.
- actions: insufficient: the 3c verdict, stays marked unproven.

Usage: python3 -I eval/fixtures18/make.py   (rewrites the fixture directory)
"""
import json
import shutil
import statistics
from pathlib import Path

D = Path(__file__).resolve().parent
OLD = {"paxos": ["paxos", "paxos1"], "two_phase": ["two_phase"], "raft": ["raft"],
       "multipaxos": ["multipaxos"]}
NEW = ["hints_v3", "sweep", "defrag", "ckpt", "admit", "placement"]
FAMS = ["actions", "guards", "writes", "conditions"]
SUF = {"d60": "", "d300": "-d300", "w60": "-w60", "s60": "-s60"}
RARE = {"actions": {"sweep"}, "guards": {"hints_v3", "ckpt", "placement"},
        "writes": {"sweep", "defrag", "admit"}}
GUARDS_KILL = {"hints_v3", "ckpt", "placement"}


def jl(path, recs):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(r) + "\n" for r in recs))


def js(path, obj):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(obj, indent=1) + "\n")


def walks(seeds, killed):
    return [{"kind": "walk", "seed": s, "index": 0, "seconds": 1.0,
             "result": {"outcome": "fail" if s in killed else "pass"}} for s in seeds]


def pair_inputs(p, target):
    goals = {f: [f"{p}:{f}:{i}" for i in range(2)] for f in FAMS}
    counts = {g: (5 if target in RARE.get(f, ()) else 100) for f in FAMS for g in goals[f]}
    js(D / "reach" / f"{p}.json", {"strongest_arm": "d60", "w60": "uniform", "counts": {"uniform": counts}})
    gen = {f: (1000.0 if (target, f) == ("admit", "writes") else 0.0) for f in FAMS}
    fam = []
    for f in FAMS:
        fam.append({"kind": "family", "family": f, "witnesses": 0 if f == "conditions" else 3,
                    "gen_seconds": gen[f]})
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


def mutant_runs(p, target, mid, base_killed, s3=True):
    for a, s in SUF.items():
        killed = base_killed if a == "d60" else set()
        if target in OLD:
            killed = set(range(10)) if a != "s60" else set()
        run_file(D / "runs" / f"{p}{s}-base-seeds0-9" / f"{mid}.jsonl", walks(range(10), killed))
        if not s3:
            continue
        extra = []
        if a == "d60":
            if target in GUARDS_KILL or mid == "ckpt-005":
                extra.append({"kind": "witness", "family": "guards", "id": "g0", "result": {"outcome": "fail"}})
            extra += [{"kind": "corpus", "name": f"{f}-{i}", "killed": False} for f in FAMS for i in range(5)]
        run_file(D / "runs" / f"{p}{s}-seeds0-49" / f"{mid}.jsonl", walks(range(50), set()) + extra)


def build():
    for sub in ("reach", "measure", "corpus", "mutants", "runs"):
        shutil.rmtree(D / sub, ignore_errors=True)
    for f in ("triage3c.json", "triage18.json", "report18.json", "report18.md", "sufficiency18.json"):
        (D / f).unlink(missing_ok=True)
    for t, pairs in OLD.items():
        mid = f"{t}-001"
        js(D / "mutants" / f"{t}.json", {"mutants": [{"id": mid, "viable": True}]})
        for p in pairs:
            pair_inputs(p, t)
            mutant_runs(p, t, mid, set(), s3=False)
    js(D / "mutants" / "multipaxos-3c.json", {"implementation": ["multipaxos-001"], "spec": []})
    for t in NEW:
        pair_inputs(t, t)
        ids = [f"{t}-{i:03d}" for i in range(1, 5)] + (["ckpt-005"] if t == "ckpt" else [])
        js(D / "mutants" / f"{t}.json", {"mutants": [{"id": m, "viable": True} for m in ids]})
        for m in ids:
            mutant_runs(t, t, m, set() if m == "ckpt-005" else {0})
    js(D / "triage3c.json", {})
    js(D / "triage18.json", {"ckpt-005": {"verdict": "equivalent"}})


def delay(p, n):
    return (1 - (1 - p) ** n) / p  # the geometric sum, closed form


def expected():
    p0 = 0.5 / 41
    out = {}
    sets = {"without_hints": ["sweep", "defrag", "ckpt", "admit", "placement"],
            "with_hints": ["hints_v3", "sweep", "defrag", "ckpt", "admit", "placement"]}
    for fam in ("actions", "guards", "writes"):
        if fam == "actions":
            out[fam] = {"result": "insufficient", "counting_targets": ["sweep"]}
            continue
        e = {"counting_targets": ["ckpt", "placement"] if fam == "guards" else ["sweep", "defrag", "admit"],
             "corrected_real": ["ckpt-005"] if fam == "guards" else []}
        for name, ts in sets.items():
            r = {}
            for n, key in ((20, "delta"), (5, "delta_N5"), (100, "delta_N100")):
                per = {t: (delay(p0, n) - 1 if fam == "guards" and t in GUARDS_KILL else 0.0) for t in ts}
                r[key] = statistics.mean(per.values())
                if n == 20:
                    r["per_target"] = per
            r["interval_90"] = [r["delta"], r["delta"]]
            r["noise_floor"] = 0.0
            r["bar"] = 1.0
            r["overruns"] = ["admit"] if fam == "writes" else []
            r["result"] = "pass" if fam == "guards" else "fail"
            e[name] = r
        e["result"] = "pass" if fam == "guards" else "fail"
        out[fam] = e
    verdict = {"actions": "stays, marked unproven", "guards": "stays", "writes": "moves"}
    return {"B": out, "verdict": {f: {"kills": "unassessed/insufficient", "verdict": v}
                                  for f, v in verdict.items()},
            "equiv_fams": {"ckpt-005": ["guards"]}, "seed": "3c+18:B:"}


if __name__ == "__main__":
    build()
    js(D / "expected" / "report18.json", expected())
    print("fixture written")
