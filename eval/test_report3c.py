#!/usr/bin/env python3
"""A synthetic run of eval/report3c.py: fake measures, corpora and runs for every mutant 3c
runs, with known per-walk kill rates, in a temporary copy of eval/. Checks the report runs end
to end and that planted cases land where the rule puts them.

Usage: python3 -I eval/test_report3c.py   (or pytest eval/test_report3c.py)

Also checks that a run with a problem (a mutant's run file missing) exits nonzero while
still writing the report.
"""
import json
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

EVAL = Path(__file__).resolve().parent
sys.path.insert(0, str(EVAL))
import report3c as R  # noqa: E402


def write_jsonl(path, recs):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(r) + "\n" for r in recs))


def walks(seed_list, rate, limit, rng):
    recs = []
    for s in seed_list:
        for k in range(limit):
            kill = rng.random() < rate
            recs.append({"kind": "walk", "seed": s, "index": k, "seconds": 0.1,
                         "result": {"outcome": "fail" if kill else "pass"}})
            if kill:
                break
    return recs


def main():
    rng = random.Random(7)
    tmp = Path(tempfile.mkdtemp())
    ev = tmp / "eval"
    for d in ("reach", "mutants"):
        shutil.copytree(EVAL / d, ev / d)
    planted = {}
    for tn, pairs in R.TARGETS:
        for p in pairs:
            for a in R.A_ARMS:
                recs = [{"kind": "walk", "seed": 1000 + i, "index": 0, "seconds": 0.1} for i in range(20)]
                if a == "d60":
                    for f in R.FAMILIES:
                        recs += [{"kind": "family", "family": f, "gen_seconds": 0.5, "witnesses": 3},
                                 {"kind": "family_done", "family": f, "seconds": 0.2}]
                write_jsonl(ev / "measure" / f"{p}{R.SUFFIX[a]}.jsonl", recs)
            write_jsonl(ev / "measure" / f"{p}-replay.jsonl",
                        [{"kind": "family_done", "family": f, "seconds": 0.2} for f in R.FAMILIES]
                        + [{"kind": "corpus_done", "name": f"{f}/R{i}", "seconds": 0.2}
                           for f in R.FAMILIES for i in range(1, 6)])
            corpus = {"default": [{"name": f"{f}/R{i}", "family": f, "walks": [1000, 1001]}
                                  for f in R.FAMILIES for i in range(1, 6)],
                      "identical_to_d60": {"d300": False, "w60": False},
                      "family_goals": {f: ["g1"] for f in R.FAMILIES}, "goal_map": {}}
            ids = R.mutant_sets(tn, p)
            corpus["by_mutant"] = {m: corpus["default"] for m, kind, _ in ids if kind == "spec"}
            (ev / "corpus").mkdir(parents=True, exist_ok=True)
            (ev / "corpus" / f"{p}.json").write_text(json.dumps(corpus))
            reach = json.loads((ev / "reach" / f"{p}.json").read_text())
            reach["counts"].setdefault(reach["w60"], {})
            for sch in reach["counts"].values():
                sch["g1"] = 5  # rare everywhere: B sufficient on rarity
            (ev / "reach" / f"{p}.json").write_text(json.dumps(reach))
            for m, kind, _ in ids:
                # Kinds: easy (killed everywhere), hard (walk rate 0.02, families kill),
                # never (equivalent-looking: no kills).
                h = planted.setdefault(m, rng.choice(["easy", "hard", "hard", "never"]))
                rate = {"easy": 0.9, "hard": 0.02, "never": 0.0}[h]
                for a in R.A_ARMS:
                    write_jsonl(ev / "runs" / f"{p}{R.SUFFIX[a]}-base-seeds0-9" / f"{m}.jsonl",
                                walks(range(10), rate, 10, rng)
                                + [{"kind": "done", "walk_limit": 10}, {"kind": "end", "status": "finished"}])
                    last = 29 if tn == "multipaxos" else 49
                    recs = []
                    if a == "d60":
                        for f in R.FAMILIES:
                            out = "fail" if h == "hard" and f == "writes" else "pass"
                            recs.append({"kind": "witness", "family": f, "group": f, "id": "x#y",
                                         "result": {"outcome": out}})
                        recs += [{"kind": "corpus", "name": c["name"], "killed": False}
                                 for c in corpus["default"]]
                    recs += walks(range(last + 1), rate, 18, rng)
                    recs += [{"kind": "done", "walk_limit": 18}, {"kind": "end", "status": "finished"}]
                    write_jsonl(ev / "runs" / f"{p}{R.SUFFIX[a]}-seeds0-{last}" / f"{m}.jsonl", recs)
    triage = {m: {"verdict": "equivalent"} for m, h in planted.items() if h == "never"}
    (ev / "triage3c.json").write_text(json.dumps(triage))
    out = subprocess.run([sys.executable, "-I", str(EVAL / "report3c.py"), "--eval", str(ev)],
                         capture_output=True, text=True)
    if out.returncode:
        print(out.stderr)
        sys.exit(1)
    res = json.loads((ev / "report3c.json").read_text())
    assert not res["problems"], res["problems"][:5]
    hard = sorted(m for m, h in planted.items() if h == "hard")
    assert set(res["real"]) == set(hard), (len(res["real"]), len(hard))
    assert res["kills"]["writes"]["shortlisted"], res["kills"]["writes"]
    assert not res["kills"]["guards"]["counted"]
    assert res["B"]["writes"]["result"] == "pass", res["B"]["writes"]
    assert res["B"]["guards"]["result"] == "fail", res["B"]["guards"]
    assert res["verdict"]["guards"]["verdict"] == "moves", res["verdict"]["guards"]
    assert res["verdict"]["writes"]["verdict"] == "stays"
    print("ok:", res["verdict"], res["A"]["result"])
    # A run with a problem: drop one mutant's run. The report is still written, and the
    # script exits 1, so nothing reads its verdicts as final.
    victim = next(ev.glob("runs/*-seeds0-*/*.jsonl"))
    victim.unlink()
    out = subprocess.run([sys.executable, "-I", str(EVAL / "report3c.py"), "--eval", str(ev)],
                         capture_output=True, text=True)
    res = json.loads((ev / "report3c.json").read_text())
    assert res["problems"], f"no problem after removing {victim}"
    assert out.returncode == 1, (out.returncode, out.stderr[-300:])
    print("ok: a report with problems exits 1:", res["problems"][:1])
    shutil.rmtree(tmp)


def test_synthetic_run():
    main()


if __name__ == "__main__":
    main()
