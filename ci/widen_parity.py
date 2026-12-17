#!/usr/bin/env python3
"""Base-versus-head parity of the raftrs model on one Spock (issue 57).

The widened inputs (`read_entries`, `propose_entries`) are in `next_local`, `wide_local` and
`wide_all` only. Every other model must do exactly what it did before, so this runs the same
`spock` over the model at a base commit and at head and compares:

  check  `spock check --max-distinct N --json` per model: outcome, distinct, generated (the
         transitions computed), distinct_by_depth and any counterexample. cert3_small and cert3
         search to the end, so their counts are the models' state counts; the others stop on
         the budget, where equal per-depth counts and equal `generated` are the evidence.
  walk   `spock walk --json` per model and seed with the dispatch weights: the same inputs,
         the same states.

    ci/widen_parity.py --spock BIN --base DIR --head DIR [--budget N] [--seeds N] [--models a,b]

DIR holds raftrs.spock and raftrs_commit.spock. Exits nonzero on any difference, and when a
compared model is missing from either side.
"""

import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import subprocess
import sys

# wide_all and wide_local: the widening of local messages. wide_snap: the snapshot-apply
# widening's shared edits (heartbeat-response resend after request_snapshot, compact to applied,
# the restart floor) change it.
# wide_read: issue 59, a new model; its State field `asks` (empty elsewhere) is stripped below.
CHANGED = {"wide_all", "wide_local", "wide_snap", "wide_read"}
DROPPED = {"seconds", "spec", "version", "seen_set", "warnings"}


def models_of(spec: pathlib.Path) -> list[str]:
    return re.findall(r"^model (\w+)", spec.read_text(), re.M)


def strip_asks(x):
    """Drop the `asks` field of issue 59's State (empty outside wide_read), which the base lacks."""
    if isinstance(x, dict):
        return {k: strip_asks(v) for k, v in x.items() if k != "asks"}
    if isinstance(x, list):
        return [strip_asks(v) for v in x]
    return x


def run(spock: str, args: list[str], spec: pathlib.Path) -> dict:
    out = subprocess.run(
        [spock, *args, str(spec)],
        capture_output=True,
        text=True,
        env={**os.environ, "SPOCK_VM": "1"},
    )
    try:
        report = json.loads(out.stdout)
    except json.JSONDecodeError:
        return {"unreadable": out.stdout[:200] + out.stderr[:200], "exit": out.returncode}
    report["exit"] = out.returncode
    return {k: v for k, v in strip_asks(report).items() if k not in DROPPED}


def check(spock: str, spec: pathlib.Path, model: str, budget: int) -> dict:
    return run(spock, ["check", "--model", model, "--max-distinct", str(budget), "--json"], spec)


def walk(spock: str, spec: pathlib.Path, model: str, seed: int, weights: list[str]) -> dict:
    return run(spock, ["walk", "--json", "--model", model, "--seed", str(seed), "--steps", "60", *weights], spec)


def summary(report: dict) -> str:
    keys = ("exit", "distinct", "generated", "depth")
    outcome = report.get("outcome", {})
    return " ".join(f"{k}={report.get(k)}" for k in keys) + f" outcome={outcome.get('kind')} {outcome.get('cause', '')}"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--spock", required=True)
    ap.add_argument("--base", required=True, type=pathlib.Path)
    ap.add_argument("--head", required=True, type=pathlib.Path)
    ap.add_argument("--budget", type=int, default=300000)
    ap.add_argument("--seeds", type=int, default=10)
    ap.add_argument("--models", default="")
    ap.add_argument("--weights", default="eval/raftrs/dispatch.json")
    ap.add_argument("--jobs", type=int, default=2)
    args = ap.parse_args()

    base_spec, head_spec = args.base / "raftrs.spock", args.head / "raftrs.spock"
    base_models, head_models = models_of(base_spec), models_of(head_spec)
    wanted = [m for m in args.models.split(",") if m] or base_models
    weights = json.loads(pathlib.Path(args.weights).read_text())["walk_args"].split()

    bad = 0

    def fail(message: str) -> None:
        nonlocal bad
        bad += 1
        print(f"::error::{message}")

    for m in sorted(set(base_models) - set(head_models)):
        fail(f"{m} is in the base and not at head")
    for m in sorted(set(head_models) - set(base_models) - CHANGED):
        print(f"new at head: {m}")
    compared = [m for m in wanted if m in head_models and m not in CHANGED]

    def both(task):
        kind, model, seed = task
        if kind == "check":
            return task, check(args.spock, base_spec, model, args.budget), check(args.spock, head_spec, model, args.budget)
        return task, walk(args.spock, base_spec, model, seed, weights), walk(args.spock, head_spec, model, seed, weights)

    tasks = [("check", m, 0) for m in compared]
    tasks += [("walk", m, s) for m in compared for s in range(args.seeds)]
    same = {"check": 0, "walk": 0}
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for (kind, model, seed), a, b in pool.map(both, tasks):
            label = f"{kind} {model}" + (f" seed {seed}" if kind == "walk" else "")
            if "unreadable" in a or "unreadable" in b:
                # A model the pinned Spock refuses reads the same on both sides.
                if a != b:
                    fail(f"{label}: unreadable output differs\n base: {a}\n head: {b}")
                else:
                    print(f"{label}: both sides unreadable ({a['unreadable'][:80]!r})")
                continue
            if a != b:
                fail(f"{label} differs\n base: {summary(a)}\n head: {summary(b)}")
                continue
            same[kind] += 1
            if kind == "check":
                print(f"{label}: same, {summary(a)} by_depth={a.get('distinct_by_depth')}")
    print(f"identical: {same['check']} checks, {same['walk']} walks over {len(compared)} models; skipped {sorted(CHANGED)}")
    if not same["check"]:
        fail("nothing compared")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
