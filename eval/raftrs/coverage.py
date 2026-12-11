#!/usr/bin/env python3
"""Gap 4: which surviving mutants did Spock's default walks reach?

    coverage.py run    --bin TEST_EXE --out DIR [--judged] [--steps 60 300] [--seeds 0..9]
                       [--jobs N]
    coverage.py report --out DIR [--rows score.json] [--json OUT]

Build the raftrs driver's tests with `RUSTFLAGS="-C instrument-coverage"` (`cargo test
--release -p raftrs-driver --test coverage --test eval --no-run`) and pass the binary.

`run` drives the default tier (D in eval/raftrs/RULE.md) on the clean code, one process per
(walk length, seed), each under its own LLVM profile. By default the binary is the `coverage`
test: D's walks and probes, with the per-seed seen set, without the `spock trace` checks. With
`--judged` it is the `eval` test, given a `mutant`-mode plan with no families, which does
exactly what D does on a mutant (10 walks per seed, strict, every input probed); on clean code
the two execute the same raft-rs code, and the judged run is the check of that. `spock walk`
flags in `SPOCK_WALK_ARGS` (e.g. `--weight deliver=12`) shape the walks in both.

`report` reads, for every mutant in eval/mutants/raftrs.json, the execution count of the code
code at the mutant's `line:col` (see count_at and locate) in vendor/raft-rs/src/raft.rs, per seed and walk length, and
joins it with score.py's per-mutant rows (--rows, from `score.py --json`) and the hand sort in
eval/raftrs/survivors.json. A mutant D misses is *unreached* if no seed executes its region,
and *reached* otherwise. Reached does not mean the mutation changed state: a comparison can run
without ever meeting the values where the mutant differs.
"""
import argparse
import collections
import concurrent.futures
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
RAFT = ROOT / "vendor/raft-rs/src/raft.rs"
WALKS = 10
NAME = re.compile(r"^vendor/raft-rs/src/raft\.rs:(\d+):(\d+): (.*)$")


def tool(name):
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    host = re.search(r"host: (\S+)", subprocess.check_output(["rustc", "-vV"], text=True))[1]
    return str(pathlib.Path(sysroot, "lib/rustlib", host, "bin", name))


def one(a, steps, seed):
    d = pathlib.Path(a.out[0], f"s{steps}", f"seed{seed}")
    d.mkdir(parents=True, exist_ok=True)
    plan = {
        "mode": "mutant", "out": str(d / "records.jsonl"), "witnesses": str(d / "witnesses"),
        "families": [], "seeds": [seed], "walks": WALKS, "steps": steps,
    }
    (d / "plan.json").write_text(json.dumps(plan))
    (d / "records.jsonl").unlink(missing_ok=True)
    for old in d.glob("prof-*.profraw"):
        old.unlink()
    (d / "bin").write_text(str(pathlib.Path(a.bin).resolve()))
    (d / "walk_args").write_text(os.environ.get("SPOCK_WALK_ARGS", ""))
    env = dict(os.environ, EVAL_PLAN=str(d / "plan.json"), SPOCK_VM="1",
               LLVM_PROFILE_FILE=str(d / "prof-%p.profraw"))
    test = "eval" if a.judged else "coverage"
    with open(d / "stderr.log", "w") as err:
        r = subprocess.run([a.bin, test, "--exact", "--ignored", "--nocapture"],
                           env=env, stdout=err, stderr=err)
    raws = sorted(map(str, d.glob("prof-*.profraw")))
    subprocess.run([tool("llvm-profdata"), "merge", "-sparse", "-o", str(d / "merged.profdata"),
                    *raws], check=True)
    return steps, seed, r.returncode


def run(a):
    jobs = [(s, seed) for s in a.steps for seed in a.seeds]
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        for steps, seed, rc in ex.map(lambda j: one(a, *j), jobs):
            print(f"steps {steps} seed {seed}: exit {rc}", flush=True)


def regions(d):
    """raft.rs's code regions as (start, end, count), counts summed over a generic function's
    instantiations, grouped by function: [(extent, regions)]."""
    exe = (d / "bin").read_text().strip()
    out = subprocess.check_output([tool("llvm-cov"), "export", "-format=text",
                                   "-skip-expansions", "-instr-profile",
                                   str(d / "merged.profdata"), exe, str(RAFT)])
    fns = collections.defaultdict(collections.Counter)
    for f in json.loads(out)["data"][0]["functions"]:
        # [line_start, col_start, line_end, col_end, count, file_id, expanded_file_id, kind]
        rs = [r for r in f["regions"] if f["filenames"][r[5]] == str(RAFT) and r[7] == 0]
        if not rs:
            continue
        extent = (min((r[0], r[1]) for r in rs), max((r[2], r[3]) for r in rs))
        for r in rs:
            fns[extent][(r[0], r[1]), (r[2], r[3])] += r[4]
    assert fns, f"{RAFT} not in the coverage of {exe}"
    return [(extent, [(a, b, c) for (a, b), c in rs.items()]) for extent, rs in fns.items()]


def count_at(fns, p, how="point", since=None):
    """How often the code at position `p` = (line, col) ran.

    `point`: the innermost region holding it, else, for a token no region covers (a `let`, a
    function body's first statement), the region that ends last before it in the same
    function. `next`: the first region starting at or after it (a match arm's body).
    `chain`: the most any region from `since` up to it ran (a `&&`/`||`: the operator is
    evaluated whenever the chain's first operand is, which later operands need not be)."""
    for (lo, hi), rs in fns:
        if not lo <= p <= hi:
            continue
        if how == "next":
            after = [r for r in rs if r[0] >= p]
            return min(after)[2] if after else 0
        if how == "chain":
            return max([r[2] for r in rs if since <= r[0] <= p] or [0])
        inside = [r for r in rs if r[0] <= p < r[1]]
        if inside:
            return max(inside, key=lambda r: r[0])[2]
        before = [r for r in rs if r[1] <= p]
        if before:
            return max(before, key=lambda r: r[1])[2]
    return 0


def statement_start(src, line):
    """The first line of the statement or condition holding `line`: after the nearest earlier
    line that ends in `;`, `{` or `}`."""
    k = line - 1
    while k > 0 and not src[k - 1].split("//")[0].rstrip().endswith((";", "{", "}")):
        k -= 1
    return (k + 1, 1)


def locate(m, src, line, col, what):
    """Where to read a mutant's execution count, and how (see count_at)."""
    if m["genre"] == "MatchArm":
        return arm_body(src, line, col), "next", None
    if re.match(r"replace (&&|\|\|) with ", what):
        return (line, col), "chain", statement_start(src, line)
    return (line, col), "point", None


def arm_body(src, line, col):
    """Where a match arm's body starts: a deleted arm changes behaviour only when the arm is
    taken, and llvm counts the arm's body, not its pattern."""
    text = "\n".join(src[line - 1:])
    i = text.index("=>", col - 1) + 2
    while text[i].isspace():
        i += 1
    before = text[:i]
    return line + before.count("\n"), i - before.rfind("\n")


def walks_summary(path):
    """The judged run's walk outcomes; the coverage test asserts every walk input is taken."""
    out = collections.Counter()
    if not path.exists():
        return dict(out)
    for line in open(path):
        r = json.loads(line)
        if r.get("kind") == "walk":
            out[r["result"]["outcome"]] += 1
    return dict(out)


def configs(outs):
    """`--out` of report: `LABEL=DIR` (or `DIR`, labelled by its name) for each `run`'s
    directory, e.g. uniform walks and weighted walks; one config per (label, walk length)."""
    for o in outs:
        label, _, d = o.rpartition("=")
        d = pathlib.Path(d)
        for sd in sorted(d.glob("s*"), key=lambda p: int(p.name[1:])):
            yield f"{label or d.name}{sd.name[1:]}", sd


def line_totals(sd):
    """raft.rs's line and region coverage over all seeds of one config."""
    seeds = sorted(sd.glob("seed*"))
    merged = sd / "all.profdata"
    subprocess.run([tool("llvm-profdata"), "merge", "-sparse", "-o", str(merged),
                    *[str(d / "merged.profdata") for d in seeds]], check=True)
    exe = (seeds[0] / "bin").read_text().strip()
    out = subprocess.check_output([tool("llvm-cov"), "export", "-summary-only",
                                   "-instr-profile", str(merged), exe, str(RAFT)])
    t = json.loads(out)["data"][0]["totals"]
    return {k: {"covered": t[k]["covered"], "count": t[k]["count"]} for k in ("lines", "regions")}


def report(a):
    mutants = json.load(open(ROOT / "eval/mutants/raftrs.json"))["mutants"]
    rows = {r["id"]: r for r in json.load(open(a.rows))}
    sort = json.load(open(ROOT / "eval/raftrs/survivors.json"))["groups"]
    group = {m: g for g, v in sort.items() for m in v["ids"]}
    cfgs, seeds, walks, totals = [], {}, {}, {}
    for name, sd in configs(a.out):
        cfgs.append(name)
        seeds[name] = [regions(d) for d in sorted(sd.glob("seed*"))]
        walks[name] = collections.Counter()
        for d in sorted(sd.glob("seed*")):
            walks[name].update(walks_summary(d / "records.jsonl"))
        totals[name] = {**line_totals(sd), "seeds": len(seeds[name]),
                        "walk_args": (next(sd.glob("seed*")) / "walk_args").read_text()
                        if (next(sd.glob("seed*")) / "walk_args").exists() else ""}
    base = cfgs[0]
    src = RAFT.read_text().split("\n")
    out = []
    for m in mutants:
        hit = NAME.match(m["name"])
        if not hit:
            continue
        line, col, what = int(hit[1]), int(hit[2]), hit[3]
        at, how, since = locate(m, src, line, col, what)
        fn = re.search(r" in (\S+)$", what) or re.search(r"^replace (\S+)", what)
        r = rows.get(m["id"])
        rec = {
            "id": m["id"], "line": line, "col": col, "mutation": what,
            "function": fn[1] if fn else None, "genre": m["genre"], "read_at": [*at, how],
            "counted": bool(r and r["status"] == "finished"
                            and r["a_tests"] not in ("timeout", "unviable", None)),
            "A": bool(r and r["A"]), "D": bool(r and r["D"]["base"] == "kill"),
            "survivor_group": group.get(m["id"]),
            # seeds of 10 whose walks executed the mutant's code, per config
            "reached": {},
        }
        for c in cfgs:
            rec["reached"][c] = sum(count_at(f, at, how, since) > 0 for f in seeds[c])
        if rec["counted"] and not rec["D"]:
            rec["class"] = ("reached" if rec["reached"][base]
                            else "walk_shape" if any(rec["reached"].values()) else "unreached")
        out.append(rec)
    summarize(out, cfgs, walks, totals)
    if a.json:
        json.dump({"base": base, "configs": totals,
                   "walks": {c: dict(w) for c, w in walks.items()}, "mutants": out},
                  open(a.json, "w"), indent=1)


def summarize(out, cfgs, walks, totals):
    """The tables of eval/raftrs/COVERAGE.md."""
    c = [r for r in out if r["counted"]]
    miss = [r for r in c if not r["D"]]
    print(f"counted {len(c)}, D kills {len(c) - len(miss)}, D misses {len(miss)}\n")
    print("| walks | judged walks | raft.rs lines | regions | D kills reached "
          "| A-only reached | A and D miss reached |")
    print("|---|---|---|---|---|---|---|")
    for k in cfgs:
        t = totals[k]
        reach = lambda xs: f"{sum(r['reached'][k] > 0 for r in xs)}/{len(xs)}"
        print(f"| {k} | {dict(walks[k]) or '-'} "
              f"| {t['lines']['covered']}/{t['lines']['count']} "
              f"| {t['regions']['covered']}/{t['regions']['count']} "
              f"| {reach([r for r in c if r['D']])} "
              f"| {reach([r for r in miss if r['A']])} "
              f"| {reach([r for r in miss if not r['A']])} |")
    print(f"\nD misses by class (base {cfgs[0]}):")
    for who, sel in [("A kills", lambda r: r["A"]), ("A misses", lambda r: not r["A"])]:
        xs = [r for r in miss if sel(r)]
        print(f"  {who} ({len(xs)}):", dict(collections.Counter(r["class"] for r in xs)))
    print("\nA and D miss, by hand-sorted group:")
    for g in sorted({r["survivor_group"] for r in miss} - {None}):
        xs = [r for r in miss if r["survivor_group"] == g]
        print(f"  {g} ({len(xs)}):",
              {r["id"]: r["class"] for r in xs if r["class"] != "unreached"})


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["run", "report"])
    ap.add_argument("--bin")
    ap.add_argument("--judged", action="store_true")
    ap.add_argument("--out", required=True, nargs="+",
                    help="run: one directory; report: LABEL=DIR for each run's directory")
    ap.add_argument("--steps", type=int, nargs="+", default=[60, 300])
    ap.add_argument("--seeds", type=int, nargs="+", default=list(range(10)))
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--rows", help="score.py --json output")
    ap.add_argument("--json")
    a = ap.parse_args()
    if a.cmd == "run":
        run(a)
    else:
        report(a)


if __name__ == "__main__":
    sys.exit(main())
