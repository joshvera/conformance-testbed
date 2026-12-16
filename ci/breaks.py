#!/usr/bin/env python3
"""Every property a spec states ships with a model that breaks it.

A property is an entry of a model's `invariants`, `step_properties`, `properties` or
`refines`, in a model that expects to pass (no `expect`, or `expect = ok`). Models that
expect a failure (the coverage traps) state no property.

A breaking model lives in the spec's directory, under `breaks/`:

- `breaks/NAME.spock`: a model of its own, such as another implementation that must fail a
  refinement (`specs/redb/breaks/torn.spock`). Every model in it breaks something.
- `breaks/NAME.patch`: a unified diff (paths `a/FILE`, `b/FILE`, relative to the spec's
  directory) that changes the spec and adds a model named `break_*`. The text above the diff
  says what the change breaks and why. A patch that no longer applies fails the check, so a
  mutant cannot drift from the spec it mutates.

Every breaking model sets `expect` to the failure it must show, and `spock check` must find
exactly that failure. A refinement is broken when its step property fails; the spec it
refines (`store::main`) names it, whichever model in the directory refines it.

    SPOCK_BIN=... ci/breaks.py            # check every break, then that every property has one
    SPOCK_BIN=... ci/breaks.py --list     # print each property and the breaks that cover it
    SPOCK_BIN=... ci/breaks.py --originals  # also: every model that states a property passes

A break only counts if the unchanged model holds the property, so `--originals` checks every
model that states one, except the few in SLOW that this check cannot afford. Each runs under a
state budget (`--max-distinct`, DEFAULT_BUDGET): a model that hits it is an error, so a new huge
model fails in minutes instead of exhausting the runner (issue 53). Size it, or add it to SLOW.

    SPOCK_BIN=... ci/breaks.py --nightly [--only specs/raftrs] [--model NAME] --max-distinct N

runs the originals alone, SLOW ones included, under a larger budget. A property violation still
fails. A model that hits the budget or the `--timeout` is reported as exhausted, not as a pass.
"""

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
SPEC_DIRS = [ROOT / "specs", ROOT / "eval" / "targets" / "specs"]
LISTS = ("invariants", "step_properties", "properties", "refines")
BREAK_PREFIX = "break_"
# Distinct states an original may reach in the PR check. Measured on hosted CI (run 49833830912):
# the largest originals are kvs medium (17.2M), kvs small (3.4M), inbox small (2.8M). A model
# that is bigger needs a BUDGETS entry, or an entry in SLOW. Memory sets the ceiling: a raft-rs
# model took up to 8.5 GB at 4M states, so a much larger default could exhaust a 16 GB runner
# before it reached the budget.
DEFAULT_BUDGET = 5_000_000
BUDGETS = {
    ("specs/kvs/kvs.spock", "medium"): 20_000_000,
}
# Models too big for a CI runner, with where they are checked instead.
SLOW = {
    ("specs/multipaxos/multipaxos.spock", "three_ballots"): "over 100M states; tests search it with a budget",
    ("specs/redb/redb.spock", "cert5"): "3.8M states, 49M edges; eval/redb/README.md, run on the Mac",
    ("specs/redb/redb.spock", "cert"): "eviction: 467,797 states, over 25 min on 3 cores; run on the Mac",
}
# Spec directories the PR check leaves out, with why. The nightly run covers them.
EXCLUDED = {
    "specs/raftrs": "issue 53: too big for a 16 GB runner (`bounded` alone has over 10^7 states), no breaking "
    "models yet, and its effect syntax needs a newer spock than this check pins; "
    ".github/workflows/nightly-raftrs.yml runs it on current vrai",
}


def blocks(text):
    """Yields (name, body) for every `model NAME { .. }` in a spec."""
    for m in re.finditer(r"^model\s+(\w+)\s*\{", text, re.M):
        i, depth = m.end(), 1
        while depth:
            depth += {"{": 1, "}": -1}.get(text[i], 0)
            i += 1
        yield m.group(1), text[m.end() : i - 1]


def setting(body, key):
    """A model's own `key = ...;`, or None when it inherits it."""
    m = re.search(r"(?:^|;|\{)\s*%s\s*=\s*(\[[^\]]*\]|[^;]*);" % key, body, re.M | re.S)
    return m.group(1).strip() if m else None


def items(value):
    return [x.strip() for x in value.strip("[]").split(",") if x.strip()]


def models(path):
    """{model: {key: value}} with `..base;` inheritance resolved."""
    text = re.sub(r"//[^\n]*", "", path.read_text())
    raw = {}
    for name, body in blocks(text):
        base = re.match(r"\s*\.\.(\w+)\s*;", body)
        raw[name] = (base.group(1) if base else None, {k: setting(body, k) for k in LISTS + ("expect",)})

    def resolve(name):
        base, own = raw[name]
        merged = dict(resolve(base)) if base else {}
        merged.update({k: v for k, v in own.items() if v is not None})
        return merged

    return {name: resolve(name) for name in raw}


def key(spec_dir, spec, name):
    """What a property is called across the repository: a refinement by the spec it refines
    (`refines store::main via ..`, from any model in the directory), anything else by its file
    and name."""
    if name.startswith("refines "):
        return ("refines", str(spec_dir.relative_to(ROOT)), "refines " + name.split()[1])
    return ("holds", str(spec.relative_to(ROOT)), name.split(": ")[0])


def under(rel, only):
    """Whether the path `rel` is `only` or inside it, by directory: `specs/raftrs` is not `specs/raftrs_x`."""
    only = only.rstrip("/")
    return not only or rel == only or rel.startswith(only + "/")


def census(excluded=True):
    """{property key: [(spec, model)]} for every property a passing model states, except in
    `legacy` copies of a spec and, unless `excluded` is False, in EXCLUDED directories."""
    props = {}
    for d in SPEC_DIRS:
        for spec in sorted(d.rglob("*.spock")):
            if {"breaks", "legacy"} & set(spec.relative_to(ROOT).parts):
                continue
            if excluded and any(str(spec.relative_to(ROOT)).startswith(x + "/") for x in EXCLUDED):
                continue
            for model, s in models(spec).items():
                if (s.get("expect") or "ok") != "ok":
                    continue
                for lst in LISTS:
                    for item in items(s.get(lst) or "[]"):
                        name = "refines " + item if lst == "refines" else item
                        props.setdefault(key(spec.parent, spec, name), []).append((spec, model))
    return props


def spock(args, cwd, timeout=None):
    out = subprocess.run(
        [os.environ["SPOCK_BIN"], "check", "--json", "--no-cache", *args],
        cwd=cwd, capture_output=True, text=True, timeout=timeout,
    )
    reports = [json.loads(l) for l in out.stdout.splitlines() if l.startswith("{")]
    if not reports:
        raise SystemExit(f"spock check {' '.join(args)} in {cwd}: no report\n{out.stderr[-2000:]}")
    return reports


def hit_budget(report):
    """Whether spock stopped at the state budget, so the model is neither passed nor failed."""
    outcome = report.get("outcome", {})
    return outcome.get("kind") == "error" and outcome.get("cause") == "budget"


def run_originals(props, budget, nightly=False, only="", model=None, timeout=None):
    """Checks every model that states a property, as `spock check` grades it, within `budget`
    distinct states (0: none). Returns (problems, exhausted, checked): a model that hits the budget
    is a problem, or in the nightly run, exhausted: the search says nothing about it. `checked`
    counts the models that ran (skipped ones excluded)."""
    problems, exhausted, checked = [], [], 0
    for spec, name in sorted({sm for v in props.values() for sm in v}):
        rel = str(spec.relative_to(ROOT))
        if not under(rel, only) or (model and name != model):
            continue
        if (rel, name) in SLOW and not nightly:
            print(f"skip {rel} {name}: {SLOW[(rel, name)]}", flush=True)
            continue
        checked += 1
        start = time.monotonic()
        try:
            limit = max(budget, BUDGETS.get((rel, name), 0)) if budget else 0
            budget_args = ["--max-distinct", str(limit)] if limit else []
            reports = spock(["--model", name, *budget_args, spec.name], spec.parent, timeout)
        except subprocess.TimeoutExpired:
            print(f"EXHAUSTED {rel} {name}: timeout after {timeout}s", flush=True)
            exhausted.append(f"{rel} model {name}: timeout after {timeout}s")
            continue
        except SystemExit as e:
            if not nightly:
                raise
            print(f"FAIL {rel} {name}: {e}", flush=True)
            problems.append(f"{rel} model {name}: {e}")
            continue
        for r in reports:
            seen = f"{r.get('distinct', 0):,} states in {time.monotonic() - start:.0f}s"
            if hit_budget(r):
                msg = f"{rel} model {name}: stopped at the {limit:,}-state budget"
                if nightly:
                    print(f"EXHAUSTED {msg}", flush=True)
                    exhausted.append(msg)
                else:
                    print(f"FAIL {msg}", flush=True)
                    problems.append(
                        f"{msg}: too big for the PR check. Add ({rel!r}, {name!r}) to SLOW in ci/breaks.py "
                        "with a reason and where it runs instead, or shrink the model")
                continue
            ok = r.get("passed")
            print(f"{'ok  ' if ok else 'FAIL'} {rel} {name}: {r.get('outcome')} ({seen})", flush=True)
            if not ok:
                problems.append(f"{rel} model {name}: expected {r.get('expected')}, got {r.get('outcome')}")
    return problems, exhausted, checked


def run_break(brk):
    """Checks one break; returns (property keys it breaks, problems)."""
    spec_dir = brk.parent.parent
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp) / spec_dir.name
        shutil.copytree(spec_dir, work)
        if brk.suffix == ".patch":
            p = subprocess.run(["patch", "-p1", "--forward", "--batch", "-s", "-d", str(work), "-i", str(brk)],
                               capture_output=True, text=True)
            if p.returncode:
                return set(), [f"{brk}: does not apply: {p.stdout.strip()} {p.stderr.strip()}"]
            files = sorted(set(re.findall(r"^\+\+\+ b/(\S+)", brk.read_text(), re.M)))
            reports = [r for f in files for r in spock(["--filter", f"{f} {BREAK_PREFIX}", f], work)]
            reports = [r for r in reports if r["model"].startswith(BREAK_PREFIX)]
        else:
            files = [str(brk.relative_to(spec_dir))]
            reports = spock(["--root", ".", files[0]], work)
    if not reports:
        return set(), [f"{brk}: no model named {BREAK_PREFIX}* (patches) or none at all"]
    broken, problems = set(), []
    for r in reports:
        where = f"{brk.relative_to(ROOT)} model {r['model']}"
        outcome = r.get("outcome", {})
        if r.get("expected", "ok") == "ok":
            problems.append(f"{where}: sets no `expect`")
        elif not r.get("passed"):
            problems.append(f"{where}: expected {r.get('expected')}, got {outcome}")
        elif outcome.get("kind") not in ("invariant", "step_property", "property") or not outcome.get("name"):
            problems.append(f"{where}: breaks nothing nameable: {outcome}")
        else:
            spec = spec_dir / r["spec"]
            broken.add(key(spec_dir, spec, outcome["name"]))
    return broken, problems


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--list", action="store_true", help="print properties and their breaks")
    ap.add_argument("--originals", action="store_true", help="also check every model that states a property")
    ap.add_argument("--max-distinct", type=int, default=DEFAULT_BUDGET,
                    help="state budget for each original; 0 for none (default %(default)s)")
    ap.add_argument("--nightly", action="store_true",
                    help="only the originals, SLOW included; a budget or timeout hit is reported, not an error")
    ap.add_argument("--only", default="", help="with --nightly: only specs whose path starts with this")
    ap.add_argument("--model", help="with --nightly: only the model of this name")
    ap.add_argument("--timeout", type=int, help="with --nightly: seconds a model may run")
    ap.add_argument("--list-models", action="store_true", help="print the models --nightly --only would run, as JSON")
    args = ap.parse_args()
    props = census(excluded=not (args.nightly or args.list_models))
    if args.list_models:
        names = sorted({m for v in props.values() for s, m in v if under(str(s.relative_to(ROOT)), args.only)})
        print(json.dumps(names))
        return
    if args.nightly:
        problems, exhausted, checked = run_originals(
            props, args.max_distinct, True, args.only, args.model, args.timeout)
        if not checked:
            problems.append(f"no model matched (--only {args.only!r}, --model {args.model!r}): nothing was checked")
        print(f"\n{checked} checked, {len(exhausted)} exhausted (not verified), {len(problems)} failed")
        for e in exhausted:
            print("exhausted:", e)
        for p in problems:
            print("error:", p)
        sys.exit(1 if problems else 0)
    problems = run_originals(props, args.max_distinct)[0] if args.originals else []
    for rel, name in sorted(SLOW):
        if not any((str(s.relative_to(ROOT)), m) == (rel, name) for v in props.values() for s, m in v):
            problems.append(f"SLOW names {rel} model {name}, which no passing model states: delete the entry")
    breaks = sorted(b for d in SPEC_DIRS for b in d.rglob("breaks/*") if b.suffix in (".spock", ".patch"))
    covered = {}
    for brk in breaks:
        got, bad = run_break(brk)
        problems += bad
        for k in got:
            covered.setdefault(k, []).append(brk.relative_to(ROOT))
        print(f"{'ok  ' if not bad else 'FAIL'} {brk.relative_to(ROOT)}: " + ", ".join(k[2] for k in sorted(got)), flush=True)
    for k in sorted(set(covered) - set(props)):
        problems.append(f"{covered[k][0]}: breaks {k[2]} in {k[1]}, which no passing model states")
    missing = sorted(set(props) - set(covered))
    for k in missing:
        spec, model = props[k][0]
        problems.append(f"{k[1]}: {k[2]} (model {model}) has no breaking model")
    if args.list:
        for k in sorted(props):
            print(f"{k[1]}\t{k[2]}\t" + " ".join(map(str, covered.get(k, ["-"]))))
    print(f"\n{len(props)} properties, {len(props) - len(missing)} with a breaking model; {len(breaks)} breaks")
    for x, why in EXCLUDED.items():
        print(f"excluded {x}: {why}")
    for p in problems:
        print("error:", p)
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
