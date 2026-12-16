#!/usr/bin/env python3
"""Fail-closed checks for the negated-guard recipes of findings.yml (vrai-lang/vrai#418).

The recipes run `spock check --experimental-negated-guards --cover negated-guards`, replay the
cases it writes on raft-rs with tests/blind.rs, and read what came back here. Each check exits
nonzero unless the experiment was valid: a missing goal, an unfinished search, no case, a
refused prefix, an unsupported input or a monitor error is never read as "nothing found".

    ci/negated_guards.py goal CHECK.json ACTION --status reached|unreachable|budget_exhausted [--cases DIR]
    ci/negated_guards.py replay REPLAY.log --challenge 0|1 --action ACTION
    ci/negated_guards.py same-search A.json B.json
    ci/negated_guards.py baseline REPLAY.log --family guards|writes --check CHECK.json --rc N
"""

import argparse
import json
import pathlib
import sys

R07 = "R-07 (a removed node's campaign started an election)"
LEARNER = "learner campaign (not R-07)"


def fail(message: str) -> None:
    print(f"::error::{message}")
    sys.exit(1)


def goals_of(report: dict) -> list[dict]:
    goals = report.get("coverage", {}).get("negated_guards")
    if goals is None:
        fail("the report has no coverage.negated_guards: the family did not run")
    return goals


def case_files(directory: pathlib.Path) -> list[dict]:
    cases = []
    for path in sorted(directory.glob("*.json")) if directory.is_dir() else []:
        if path.name == "goals.json":
            continue
        case = json.loads(path.read_text())
        if case.get("family") == "negated_guard":
            cases.append(case)
    return cases


def goal(args: argparse.Namespace) -> None:
    report = json.load(open(args.check))
    found = [g for g in goals_of(report) if g["action"] == args.action]
    if len(found) != 1:
        fail(f"{len(found)} negated-guard goals for {args.action}; the inventory is {[g['action'] for g in goals_of(report)]}")
    g = found[0]
    print(json.dumps({k: g.get(k) for k in ("id", "action", "status", "searched_depth", "reason")}))
    if g["status"] != args.status:
        fail(f"{args.action}: status {g['status']}, expected {args.status}")
    cases = [c for c in case_files(pathlib.Path(args.cases)) if c["goal"] == g["id"]] if args.cases else None
    if args.status == "reached":
        if not g.get("probe"):
            fail(f"{args.action}: reached without a probe")
        if cases is not None:
            if len(cases) != 1:
                fail(f"{args.action}: {len(cases)} cases for goal {g['id']}")
            steps = cases[0]["inputs"]
            if steps[-1].get("expect") != "refused" or steps[-1]["action"] != args.action:
                fail(f"{args.action}: the case does not end in its own refused input")
            print(f"case {g['id']}: {len(steps) - 1} legal inputs, then {steps[-1]['action']} {steps[-1]['args']} refused")
    else:
        if g.get("probe"):
            fail(f"{args.action}: a {args.status} goal carries a probe")
        if cases:
            fail(f"{args.action}: a case was written for a {args.status} goal")


def summaries(log: str) -> list[dict]:
    out = []
    for line in open(log, errors="replace"):
        if line.startswith("BLIND-SUMMARY "):
            out.append(json.loads(line[len("BLIND-SUMMARY "):]))
    return out


def replay(args: argparse.Namespace) -> None:
    mine = [s for s in summaries(args.log) if s["run"].get("family") == "negated_guard"]
    if len(mine) != 1:
        fail(f"{len(mine)} negated_guard summaries in {args.log}: no case was replayed")
    s = mine[0]
    if s["run"].get("challenge") != (args.challenge == "1"):
        fail(f"the replay ran with challenge {s['run'].get('challenge')}")
    verdicts = s["verdicts"]
    print("NG-VERDICTS " + json.dumps(verdicts, sort_keys=True))
    print("NG-BY-ACTION " + json.dumps(s["by_action"], sort_keys=True))
    print("NG-CAMPAIGNS-STARTED " + json.dumps(s["campaigns_started"], sort_keys=True))
    for bad in ("invalid_experiment", "prefix_failure", "inconclusive", "implementation_failure"):
        if verdicts.get(bad):
            fail(f"{verdicts[bad]} cases are {bad}: the experiment says nothing until they are explained")
    if s["monitor_errors"]:
        fail(f"{s['monitor_errors']} journals the monitor could not read")
    row = s["by_action"].get(args.action)
    if not row:
        fail(f"no replayed case ends in {args.action}")
    n = s["cases_by_action"].get(args.action, 0)
    if not n:
        fail(f"no case count for {args.action} in the summary")
    if s.get("masked_campaigns"):
        fail(f"{s['masked_campaigns']} final campaigns follow a prefix that already fired campaign_guard: their own hit is hidden")
    hits = s["hits"]
    removed = hits.get(R07, 0)
    result = {"cases": n, "row": row, "r07": removed, "learner": hits.get(LEARNER, 0), "challenge": args.challenge}
    print("NG-RESULT " + json.dumps(result, sort_keys=True))
    if args.challenge == "0":
        # The harness control: the same cases with the driver refusing, as it normally does.
        if row != {"clean": n}:
            fail(f"challenge off: {args.action} is not all clean: {row}")
        if removed or hits.get(LEARNER, 0):
            fail(f"challenge off: a campaign started an election: {hits}")
        if s["run"]["probes"].get(f"{args.action} refused") != n:
            fail(f"challenge off: not every probe was an explicit refusal: {s['run']['probes']}")
        return
    if not removed:
        # A valid experiment that did not find R-07: say so and fail, since this job is the
        # known-answer acceptance test and a pass must mean the guard's absence was observed.
        print(f"::error::valid experiment, R-07 not found: {result}")
        sys.exit(3)
    if row.get("conformance_finding") != n or row.get("oracle_finding", 0) < 1:
        fail(f"R-07 was hit but the verdicts do not say so: {row}")
    print(f"R-07 found by the negated-guard family alone: {removed} of {n} {args.action} cases")


def baseline(args: argparse.Namespace) -> None:
    """What a legacy family's cases did on raft-rs with the driver's guard challenge on.

    A miss means zero qualifying hits in a valid experiment: a search that did not finish, a
    nonzero exit of spock, a replay that stopped early or a monitor error is an invalid
    baseline, reported as such and failed, never a miss.
    """
    report = json.load(open(args.check))
    kind = report.get("outcome", {}).get("kind")
    problems = []
    if args.rc != 0:
        problems.append(f"spock check exited {args.rc}")
    if kind != "ok":
        problems.append(f"the search outcome is {kind!r}, not a finished search")
    mine = [s for s in summaries(args.log) if s["run"].get("family") == args.family[:-1]]
    if len(mine) != 1:
        fail(f"{len(mine)} {args.family} summaries in {args.log}: no case was replayed, which is no baseline miss")
    s = mine[0]
    if s["monitor_errors"] or s["walk_errors"]:
        problems.append(f"{s['monitor_errors']} monitor errors, {s['walk_errors']} walk errors")
    if s["stopped"]:
        problems.append(f"replays stopped early: {s['stopped']}")
    result = {
        "family": args.family,
        "cases": s["runs"],
        "stopped": s["stopped"],
        "campaign_guard_hits": s["hits"].get("State::campaign_guard", 0),
        "removed_node_elections": s["stats"]["unpromotable_removed"],
        "learner_elections": s["stats"]["unpromotable_learner"],
    }
    if not s["runs"]:
        problems.append("no case was replayed")
    result["valid"] = not problems
    print("NG-BASELINE " + json.dumps(result, sort_keys=True))
    if problems:
        fail(f"invalid {args.family} baseline, not a miss: " + "; ".join(problems))


def same_search(args: argparse.Namespace) -> None:
    a, b = (json.load(open(f)) for f in (args.a, args.b))
    for key in ("distinct", "depth"):
        if not isinstance(a.get(key), int) or not isinstance(b.get(key), int):
            fail(f"{key} is missing from a report: {a.get(key)!r}, {b.get(key)!r}")
        if a.get(key) != b.get(key):
            fail(f"{key}: {a.get(key)} without the flag, {b.get(key)} with it")
    print(f"identical search: {a.get('distinct')} distinct states, depth {a.get('depth')}")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(required=True)
    g = sub.add_parser("goal")
    g.add_argument("check")
    g.add_argument("action")
    g.add_argument("--status", required=True, choices=["reached", "unreachable", "budget_exhausted"])
    g.add_argument("--cases")
    g.set_defaults(run=goal)
    r = sub.add_parser("replay")
    r.add_argument("log")
    r.add_argument("--challenge", required=True, choices=["0", "1"])
    r.add_argument("--action", required=True)
    r.set_defaults(run=replay)
    b = sub.add_parser("baseline")
    b.add_argument("log")
    b.add_argument("--family", required=True, choices=["guards", "writes"])
    b.add_argument("--check", required=True, help="the report of the search")
    b.add_argument("--rc", required=True, type=int, help="the exit code of the search")
    b.set_defaults(run=baseline)
    s = sub.add_parser("same-search")
    s.add_argument("a")
    s.add_argument("b")
    s.set_defaults(run=same_search)
    args = ap.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
