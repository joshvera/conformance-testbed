#!/usr/bin/env python3
"""Score the width experiment (eval/raftrs/WIDTH.md) against the wide baseline.

    width.py RUNS_DIR [--base eval/raftrs/results/wide/scored.json] [--json OUT]

D: a failing verdict or panic in the first 10 walks of a seed (score.py's rule). D+err: also
an `error` whose message starts "driver error". Counted mutants and A come from the baseline.
"""
import argparse
import json
import pathlib

from score import BASE_WALKS, KILL, records

PRE = ["049", "173", "174", "196", "094", "122", "418", "417", "108", "274", "461",
       "452", "453", "470", "472", "473", "474", "475", "476", "477"]
BAR = 14


def score(path):
    status, walks = None, {}
    for r in records(path):
        if r.get("kind") == "end":
            status = r["status"]
        elif r.get("kind") == "walk":
            walks.setdefault(r["seed"], []).append((r["index"], r["result"]))
    d = err = False
    for ws in walks.values():
        for idx, res in sorted(ws, key=lambda w: w[0]):
            if idx >= BASE_WALKS:
                break
            o = res["outcome"]
            if o in KILL:
                d = True
                break
            if o == "error":
                err |= res.get("message", "").startswith("driver error")
                break
    return status, d, d or err


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("runs")
    ap.add_argument("--base", default=str(pathlib.Path(__file__).parent / "results/wide/scored.json"))
    ap.add_argument("--json")
    a = ap.parse_args()
    base = {r["id"]: r for r in json.load(open(a.base))}
    fin = [i for i, r in base.items() if "seeded" not in i and r["status"] == "finished"
           and r["a_tests"] not in ("timeout", "unviable", None)]
    rows = {}
    for i in fin:
        p = pathlib.Path(a.runs) / f"{i}.jsonl"
        status, d, de = score(p) if p.exists() else (None, False, False)
        rows[i] = {"status": status, "D": d, "D+err": de, "A": base[i]["A"],
                   "old_D": base[i]["D"]["base"] == "kill"}
    pre = [f"raftrs-{n}" for n in PRE]
    kd = [i for i in pre if rows[i]["D"]]
    ke = [i for i in pre if rows[i]["D+err"]]
    print(f"pre-registered 20: D {len(kd)}, D+err {len(ke)} (bar {BAR}): "
          f"{'claim survives' if len(ke) >= BAR else 'claim falsified'}")
    print("  killed D+err:", ke)
    print("  survived:", [i for i in pre if not rows[i]["D+err"]])
    resid = [i for i, r in rows.items() if r["A"] and not r["old_D"]]
    other = [i for i in resid if i not in pre]
    print(f"A-only on wide: {len(resid)}; of the other {len(other)}: "
          f"D {sum(rows[i]['D'] for i in other)}, D+err {sum(rows[i]['D+err'] for i in other)}",
          [i for i in other if rows[i]["D+err"]])
    lost = [i for i, r in rows.items() if r["old_D"] and not r["D"]]
    print(f"D kills: {sum(r['D'] for r in rows.values())} of {len(rows)} (wide {sum(r['old_D'] for r in rows.values())});"
          f" D+err {sum(r['D+err'] for r in rows.values())}; lost: {len(lost)}",
          [(i, rows[i]["status"]) for i in lost])
    gain_not_a = [i for i, r in rows.items() if r["D"] and not r["old_D"] and not r["A"]]
    print("new D kills A misses:", gain_not_a)
    if a.json:
        json.dump(rows, open(a.json, "w"), indent=1)


if __name__ == "__main__":
    main()
