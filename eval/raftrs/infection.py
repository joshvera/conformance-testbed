#!/usr/bin/env python3
"""Do the surviving mutants the default walks reach change raft-rs's state at all?

    infection.py --config uniform=SPOCK_BIN [--config weighted=PATCHED_SPOCK_BIN] \
        [--jobs 4] [--json eval/raftrs/infection.json] [--only ID ...] [--explain]

`--explain` reruns each mutant whose internal state differs, dumping `RaftRs::internal` in
full at its first differing event, and the clean run's there, and stores the differing
fields' clean and mutant text under `explain`.

Follows eval/raftrs/coverage.py. For every counted mutant the default tier (D) misses whose
code some walk executes (coverage.json `reached` or `walk_shape`, killed by raft-rs's tests or
not), builds raft-rs with the mutant and runs the raftrs driver's `infection` test over D's
walks (`--seeds` seeds x 10 walks of 60 steps of `--model`, every probe, the seen set) with
the first config whose walks reach it (with `--only`, the first config): `uniform` (D's own) or `weighted` (`--weight` as WEIGHTS below, patched
spock). The test compares, after every step and probe, the observation the model checks and
`RaftRs::internal` (every field the driver can read, plus the network's full messages) with a
recorded clean run, and the mutant lands in one class:

- `stopped`: a walk input refused, a driver error or a panic (a kill had D run these walks);
- `observed`: the observation differs somewhere, yet D passed (the model allows the change),
  or, for `weighted`, D never ran these walks;
- `unobserved`: some internal field differs, the observation never does;
- `not_infected`: nothing differs: the mutated code never changed state on these walks.
"""
import argparse
import concurrent.futures
import json
import os
import pathlib
import shutil
import subprocess
import threading

ROOT = pathlib.Path(__file__).resolve().parents[2]
RAFT = "vendor/raft-rs/src/raft.rs"
# The weighted walks of model `wide` (eval/raftrs/dispatch.json walk_args); `small` has no
# tick, and `--weight` ignores an action a model lacks.
WEIGHTS = ("--weight campaign=1 --weight drop=1 --weight deliver=12 --weight beat=3 "
           "--weight propose=4 --weight transfer=1 --weight tick=4")
SCRATCH = pathlib.Path(os.environ.get("INFECTION_SCRATCH", "/tmp/infection"))
SEEDS, MODEL = 10, "wide"


def build(tree):
    """Builds the driver's `coverage` test in `tree`; its executable."""
    out = subprocess.run(
        ["cargo", "test", "--release", "-p", "raftrs-driver", "--test", "coverage",
         "--no-run", "--message-format=json"],
        cwd=tree, capture_output=True, text=True,
        env=dict(os.environ, CARGO_TARGET_DIR=str(tree / "target")))
    if out.returncode:
        raise RuntimeError(out.stderr[-2000:])
    for line in out.stdout.splitlines():
        r = json.loads(line)
        if r.get("reason") == "compiler-artifact" and r.get("executable") \
                and r["target"]["name"] == "coverage":
            return r["executable"]
    raise RuntimeError("no coverage test executable")


def run(exe, tree, cfg, ref, out=None, dump=None):
    plan = tree / "plan.json"
    plan.write_text(json.dumps({
        "mode": "mutant", "out": "/dev/null", "witnesses": str(tree / "w"), "families": [],
        "seeds": list(range(SEEDS)), "walks": 10, "steps": 60}))
    env = dict(os.environ, EVAL_PLAN=str(plan), SPOCK_VM="1", SPOCK_BIN=cfg["spock"],
               SPOCK_WALK_ARGS=cfg["walk_args"], INFECTION_REF=str(ref), WALK_MODEL=MODEL)
    if out:
        env["INFECTION_OUT"] = str(out)
    if dump:
        env["INFECTION_DUMP"], env["INFECTION_DUMP_OUT"] = dump
    r = subprocess.run([exe, "infection", "--exact", "--ignored"], env=env,
                       capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(r.stdout[-2000:] + r.stderr[-2000:])


def explain(exe, clean_exe, tree, cfg, ref, event, fields):
    """The clean and mutant text of each field that first differs, at `event`."""
    texts = []
    for e in (clean_exe, exe):
        f = tree / "dump.json"
        f.unlink(missing_ok=True)
        run(e, tree, cfg, ref, out=tree / "summary.json", dump=(event, str(f)))
        texts.append(json.loads(f.read_text()))
    return {"event": event, "fields": {k: {"clean": texts[0][k], "mutant": texts[1][k]}
                                       for k in fields}}


def classify(s):
    if s["stops"]:
        return "stopped"
    if s["first_observed"]:
        return "observed"
    if s["first_internal"]:
        return "unobserved"
    return "not_infected"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", action="append", required=True,
                    help="uniform=SPOCK_BIN or weighted=SPOCK_BIN (spock with --weight)")
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--json", default=str(ROOT / "eval/raftrs/infection.json"))
    ap.add_argument("--only", nargs="*")
    ap.add_argument("--explain", action="store_true")
    ap.add_argument("--seeds", type=int, default=10, help="seeds of 10 walks each")
    ap.add_argument("--model", default="wide", help="the model walked (small: the Dec 7 run)")
    a = ap.parse_args()
    global SEEDS, MODEL
    SEEDS, MODEL = a.seeds, a.model
    cfgs = {}
    for c in a.config:
        name, _, spock = c.partition("=")
        cfgs[name] = {"spock": spock, "walk_args": WEIGHTS if name == "weighted" else ""}
    cov = json.load(open(ROOT / "eval/raftrs/coverage.json"))
    todo = []
    for m in cov["mutants"]:
        if a.only:
            # Named mutants run on the first config, reached or not.
            if m["id"] not in a.only:
                continue
            cfg = next(iter(cfgs))
        elif m.get("class") not in ("reached", "walk_shape"):
            continue
        else:
            cfg = next((c for c in cfgs if m["reached"].get(f"{c}60")), None)
        if cfg:
            todo.append((m, cfg))
    mutants = {m["id"]: m for m in json.load(open(ROOT / "eval/mutants/raftrs.json"))["mutants"]}

    # One scratch tree per worker, each with its own target directory.
    SCRATCH.mkdir(parents=True, exist_ok=True)
    trees = []
    for i in range(a.jobs):
        t = SCRATCH / f"w{i}"
        # shutil.copy, not copy2: a kept target/ must not see a copied source as older.
        shutil.copytree(ROOT, t, dirs_exist_ok=True, symlinks=True, copy_function=shutil.copy,
                        ignore=shutil.ignore_patterns("target", ".git", "*.profraw"))
        trees.append(t)
    # Copied out: trees[0] rebuilds the same path with each mutant.
    clean_exe = str(SCRATCH / "coverage-clean")
    shutil.copy(build(trees[0]), clean_exe)
    refs = {}
    for c in cfgs:
        refs[c] = SCRATCH / f"{c}.ref"
        run(clean_exe, trees[0], cfgs[c], refs[c])
        print(f"recorded clean {c}", flush=True)
    original = (ROOT / RAFT).read_text()
    free = list(trees)
    lock = threading.Lock()
    results = {}

    def one(job):
        m, cfg = job
        with lock:
            tree = free.pop()
        try:
            (tree / RAFT).write_text(original)
            p = subprocess.run(["patch", "--silent", "--forward", "--no-backup-if-mismatch",
                                "-r", "-", str(tree / RAFT)],
                               input=mutants[m["id"]]["change"]["diff"], text=True)
            if p.returncode:
                return m["id"], {"error": "the diff doesn't apply"}
            try:
                exe = build(tree)
                out = tree / "summary.json"
                run(exe, tree, cfgs[cfg], refs[cfg], out)
                s = json.loads(out.read_text())
            except RuntimeError as e:
                return m["id"], {"config": cfg, "error": str(e)[-1500:]}
            r = {"config": cfg, "class": classify(s), **s}
            if a.explain and s["first_internal"]:
                r["explain"] = explain(exe, clean_exe, tree, cfgs[cfg], refs[cfg],
                                       *s["first_internal"])
            return m["id"], r
        finally:
            (tree / RAFT).write_text(original)
            with lock:
                free.append(tree)

    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        for mid, r in ex.map(one, todo):
            results[mid] = r
            print(mid, r.get("config"), r.get("class") or r.get("error", "")[:200], flush=True)
    for m, _ in todo:
        results[m["id"]].update({k: m[k] for k in ("mutation", "function", "A")},
                                coverage_class=m.get("class"))
    json.dump(results, open(a.json, "w"), indent=1)
    shutil.rmtree(SCRATCH / "w0" / "w", ignore_errors=True)


if __name__ == "__main__":
    main()
