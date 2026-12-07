#!/usr/bin/env python3
"""Join the infection audit (audit.py) with the eval's verdicts (score.py --json).

  audit_report.py --audit DIR --rows ROWS.json [--json OUT]

Per counted mutant: whether A (raft-rs's tests + trace) and D (the default tier, base budget)
kill it, the audit's class (observed / hidden / clean / diverged / crashed / ...), and
whether a view disagrees on some event (`view_fails` > 0). Prints the tables of
research/reports/Driver observability.md.
"""
import argparse
import collections
import json
from pathlib import Path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--audit", required=True)
    ap.add_argument("--rows", required=True)
    ap.add_argument("--json")
    ap.add_argument("--coverage", help="eval/raftrs/coverage.json (Gap 4 reach, model small)")
    args = ap.parse_args()
    audit = {p.stem: json.loads(p.read_text()) for p in Path(args.audit).glob("*.json")}
    rows = {r["id"]: r for r in json.loads(Path(args.rows).read_text())}
    out = []
    for i, r in sorted(rows.items()):
        if not i.startswith("raftrs-") or "seeded" in i:
            continue
        a = audit.get(i)
        counted = r["status"] == "finished" and r.get("a_tests") not in ("timeout", "unviable")
        d = r["D"]["base"]
        out.append({
            "id": i,
            "counted": counted,
            "A": bool(r["A"]),
            "D": d,
            "class": a["class"] if a else "missing",
            "views": (a or {}).get("view_fails", 0) > 0,
            "view_names": sorted({g.split(":")[0] for g in (a or {}).get("view_groups", {})}),
            "hidden": sorted({g.split(".", 2)[-1] for g in (a or {}).get("hidden_groups", {})}),
            "name": (a or {}).get("name", ""),
        })
    counted = [x for x in out if x["counted"]]
    print(f"counted {len(counted)}; audited {sum(x['class'] != 'missing' for x in counted)}")
    t = collections.Counter((x["D"], x["class"]) for x in counted)
    print("\nD verdict x audit class (counted):")
    for (d, c), n in sorted(t.items()):
        print(f"  D={d:8} {c:10} {n}")
    miss = [x for x in counted if x["D"] == "pass"]
    t = collections.Counter((x["A"], x["class"]) for x in miss)
    print("\nD misses, by A and class:")
    for (a, c), n in sorted(t.items()):
        print(f"  A={'kill' if a else 'miss':4} {c:10} {n}")
    print("\nD misses a view catches:")
    for x in miss:
        if x["views"]:
            print(f"  {x['id']} A={'kill' if x['A'] else 'miss'} {x['class']} views={x['view_names']} {x['name'][:90]}")
    print("\nD misses, class hidden (groups):")
    for x in miss:
        if x["class"] == "hidden":
            print(f"  {x['id']} A={'kill' if x['A'] else 'miss'} views={x['view_names']} {x['hidden'][:4]} {x['name'][:80]}")
    print("\nD misses, class observed (the model accepts a different observation):")
    for x in miss:
        if x["class"] == "observed":
            print(f"  {x['id']} A={'kill' if x['A'] else 'miss'} {x['name'][:100]}")
    print("\nD kills the audit calls clean (check: should be none):")
    for x in counted:
        if x["D"] == "kill" and x["class"] == "clean":
            print(f"  {x['id']} {x['name'][:100]}")
    print("\nD errors (driver could not map the implementation's state; not counted as kills):")
    for x in counted:
        if x["D"] == "unknown":
            print(f"  {x['id']} A={'kill' if x['A'] else 'miss'} audit={x['class']} {x['name'][:90]}")
    if args.coverage:
        cov = {m["id"]: m for m in json.loads(Path(args.coverage).read_text())["mutants"]}
        groups = collections.defaultdict(collections.Counter)
        for x in miss:
            if x["class"] != "clean":
                continue
            c = cov[x["id"]]
            reach = "reached" if c["reached"]["weighted60"] or c["reached"]["uniform60"] else (
                "longer_walks" if any(c["reached"].values()) else "unreached")
            groups[reach][c["function"].split("::")[-1]] += 1
        for reach, fns in sorted(groups.items()):
            print(f"\nD misses not infected, {reach} by the small model's walks ({sum(fns.values())}):")
            print("  " + ", ".join(f"{f} {n}" for f, n in fns.most_common()))
    if args.json:
        Path(args.json).write_text(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
