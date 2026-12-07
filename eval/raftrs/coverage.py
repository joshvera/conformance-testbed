#!/usr/bin/env python3
"""Gap 4: which surviving mutants did Spock's default walks reach?

    coverage.py run    --bin TEST_EXE --out DIR [--steps 60 300] [--seeds 0..9] [--jobs 4]
    coverage.py report --bin TEST_EXE --out DIR [--rows score.json] [--json OUT]

`run` replays the default tier (D in eval/raftrs/RULE.md) on the clean code, one process per
(walk length, seed), each under its own LLVM profile: the eval test built with
`-C instrument-coverage`, given a `mutant`-mode plan with no families, so it does exactly what
D does on a mutant (10 walks per seed, strict, every input probed, the per-seed seen set).

`report` reads, for every mutant in eval/mutants/raftrs.json, the execution count of the code
region at the mutant's `line:col` (a deleted match arm's body) in vendor/raft-rs/src/raft.rs, per seed and walk length, and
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
    d = pathlib.Path(a.out, f"s{steps}", f"seed{seed}")
    d.mkdir(parents=True, exist_ok=True)
    plan = {
        "mode": "mutant", "out": str(d / "records.jsonl"), "witnesses": str(d / "witnesses"),
        "families": [], "seeds": [seed], "walks": WALKS, "steps": steps,
    }
    (d / "plan.json").write_text(json.dumps(plan))
    (d / "records.jsonl").unlink(missing_ok=True)
    env = dict(os.environ, EVAL_PLAN=str(d / "plan.json"),
               LLVM_PROFILE_FILE=str(d / "prof-%p.profraw"))
    with open(d / "stderr.log", "w") as err:
        r = subprocess.run([a.bin, "eval", "--exact", "--ignored", "--nocapture"],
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


def segments(a, profdata):
    out = subprocess.check_output([tool("llvm-cov"), "export", "-format=text",
                                   "-instr-profile", str(profdata), a.bin, str(RAFT)])
    files = [f for f in json.loads(out)["data"][0]["files"] if f["filename"] == str(RAFT)]
    assert files, f"{RAFT} not in the coverage of {a.bin}"
    # [line, col, count, has_count, is_region_entry, is_gap]
    return [s for s in files[0]["segments"] if s[3] and not s[5]]


def count_at(segs, line, col):
    """Execution count of the innermost region holding (line, col): the last counted segment
    starting at or before it (llvm-cov's own rule for a line's column)."""
    best = None
    for s in segs:
        if (s[0], s[1]) <= (line, col):
            best = s
        else:
            break
    return best[2] if best else 0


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
    out = collections.Counter()
    for line in open(path):
        r = json.loads(line)
        if r.get("kind") == "walk":
            out[r["result"]["outcome"]] += 1
    return dict(out)


def report(a):
    mutants = json.load(open(ROOT / "eval/mutants/raftrs.json"))["mutants"]
    rows = {r["id"]: r for r in json.load(open(a.rows))}
    sort = json.load(open(ROOT / "eval/raftrs/survivors.json"))["groups"]
    group = {m: g for g, v in sort.items() for m in v["ids"]}
    steps = sorted(int(p.name[1:]) for p in pathlib.Path(a.out).glob("s*"))
    segs, walks = {}, {}
    for s in steps:
        for d in sorted(pathlib.Path(a.out, f"s{s}").glob("seed*")):
            segs[s, int(d.name[4:])] = segments(a, d / "merged.profdata")
            walks[s, int(d.name[4:])] = walks_summary(d / "records.jsonl")
    src = RAFT.read_text().split("\n")
    out = []
    for m in mutants:
        hit = NAME.match(m["name"])
        if not hit:
            continue
        line, col, what = int(hit[1]), int(hit[2]), hit[3]
        at = arm_body(src, line, col) if m["genre"] == "MatchArm" else (line, col)
        fn = re.search(r" in (\S+)$", what) or re.search(r"^replace (\S+)", what)
        r = rows.get(m["id"])
        rec = {
            "id": m["id"], "line": line, "col": col, "mutation": what,
            "function": fn[1] if fn else None,
            "counted": bool(r and r["status"] == "finished"
                            and r["a_tests"] not in ("timeout", "unviable", None)),
            "A": bool(r and r["A"]), "D": bool(r and r["D"]["base"] == "kill"),
            "survivor_group": group.get(m["id"]),
        }
        for s in steps:
            counts = [count_at(segs[k], *at) for k in sorted(segs) if k[0] == s]
            rec[f"seeds_{s}"] = sum(c > 0 for c in counts)
            rec[f"count_{s}"] = sum(counts)
        out.append(rec)
    summarize(out, steps, walks)
    if a.json:
        json.dump({"steps": steps, "seeds_per_length": len(segs) // max(len(steps), 1),
                   "walks": {f"{s}/{seed}": w for (s, seed), w in sorted(walks.items())},
                   "mutants": out}, open(a.json, "w"), indent=1)


def summarize(out, steps, walks):
    for s in steps:
        w = collections.Counter()
        for (k, _), c in walks.items():
            if k == s:
                w.update(c)
        print(f"{s}-step walks (clean): {dict(w)}")
    c = [r for r in out if r["counted"]]
    miss = [r for r in c if not r["D"]]
    print(f"counted {len(c)}, D kills {len(c) - len(miss)}, D misses {len(miss)}")
    for s in steps:
        k = f"seeds_{s}"
        print(f"\n== {s}-step walks: region executed by >=1 of the seeds ==")
        print(f"  D kills reached: {sum(r[k] > 0 for r in c if r['D'])}/{len(c) - len(miss)}")
        for label, sel in [("A kills, D misses", lambda r: r["A"]),
                           ("A and D miss", lambda r: not r["A"])]:
            xs = [r for r in miss if sel(r)]
            print(f"  {label}: {len(xs)}: reached {sum(r[k] > 0 for r in xs)}, "
                  f"unreached {sum(r[k] == 0 for r in xs)}")
        print("  A and D miss, by hand-sorted group:")
        for g in sorted({r["survivor_group"] for r in miss if not r["A"]} - {None}):
            xs = [r for r in miss if r["survivor_group"] == g]
            print(f"    {g}: {len(xs)}: reached {sum(r[k] > 0 for r in xs)} "
                  f"{[r['id'] for r in xs if r[k] > 0]}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["run", "report"])
    ap.add_argument("--bin", required=True)
    ap.add_argument("--out", required=True)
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
