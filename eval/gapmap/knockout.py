#!/usr/bin/env python3
"""Knock-out check of gapmap.py on Multi-Paxos: drop one action from the model, and ask
whether the gap map points at the code that action drives.

    knockout.py --bin COVERAGE_EXE --out DIR [--seeds 0..4] [--walks 10] [--steps 60]

For the full model and each knock-out (one `next` alternative deleted, its driver action
dropped from the probes), runs crates/drivers/multipaxos/tests/coverage.rs under its own LLVM
profile. Then, for each knock-out, gapmap.py with the knock-out's walks as `--walk` and the
full model's walks as `--ref`, over crates/consensus/src/multipaxos.rs. The truth is the
implementation method the dropped action calls. Reported: the rank of the first frontier in
that method (by reference lines at stake), the share of the gap's lines charged to it, and the
baseline's rank (functions by uncovered lines).
"""
import argparse, collections, json, os, pathlib, re, subprocess, sys
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from gapmap import llvm

ROOT = pathlib.Path(__file__).resolve().parents[2]
SPEC = ROOT / "specs/multipaxos/multipaxos.spock"
SRC = ROOT / "crates/consensus/src/multipaxos.rs"
# action -> the implementation method its driver method calls (crates/drivers/multipaxos)
TRUTH = {
    "become_leader": "become_leader", "handle_prepare": "on_prepare",
    "handle_prepare_replies": "on_prepare_replies", "take_new_request": "take_request",
    "handle_accept": "on_accept", "handle_accept_replies": "on_accept_replies",
    "handle_commit_notice": "on_commit_notice",
}


def knock(action, d):
    text = SPEC.read_text()
    pat = re.compile(r"^\s*(any [^{]*\{ )?self\." + action + r"\(r(, [mb])?\)( \})?,\n", re.M)
    new, n = pat.subn("", text, count=1)
    assert n == 1, action
    p = d / f"{action}.spock"
    p.write_text(new)
    return p


def run(a, name, spec, drop):
    d = pathlib.Path(a.out, name)
    d.mkdir(parents=True, exist_ok=True)
    for old in d.glob("*.profraw"):
        old.unlink()
    plan = {"mode": "mutant", "out": str(d / "records.jsonl"), "witnesses": str(d / "w"),
            "families": [], "seeds": a.seeds, "walks": a.walks, "steps": a.steps}
    (d / "plan.json").write_text(json.dumps(plan))
    env = dict(os.environ, EVAL_PLAN=str(d / "plan.json"), GAP_SPEC=str(spec), GAP_DROP=drop,
               LLVM_PROFILE_FILE=str(d / "p-%p.profraw"))
    r = subprocess.run([a.bin, "coverage", "--exact", "--ignored"], env=env,
                       capture_output=True, text=True)
    if r.returncode:
        sys.exit(f"{name}: {r.stdout[-2000:]}{r.stderr[-2000:]}")
    subprocess.run([llvm("llvm-profdata"), "merge", "-sparse", "-o", str(d / "m.profdata"),
                    *map(str, d.glob("*.profraw"))], check=True)
    return d / "m.profdata"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--seeds", type=int, nargs="+", default=list(range(5)))
    ap.add_argument("--walks", type=int, default=10)
    ap.add_argument("--steps", type=int, default=60)
    a = ap.parse_args()
    out = pathlib.Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    full = run(a, "full", SPEC, "")
    rows = []
    for action, method in TRUTH.items():
        spec = knock(action, out)
        prof = run(a, action, spec, action)
        js = out / f"{action}.gap.json"
        subprocess.run([sys.executable, str(pathlib.Path(__file__).parent / "gapmap.py"),
                        "--walk", f"{a.bin}={prof}", "--ref", f"{a.bin}={full}",
                        "--src", str(SRC), "--spec", str(spec), "--json", str(js)],
                       check=True, capture_output=True)
        g = json.load(open(js))
        frs = sorted(g["frontiers"], key=lambda f: -f["ref_lines"])
        total = sum(f["ref_lines"] for f in frs)
        rank = next((i for i, f in enumerate(frs, 1) if f["function"].endswith("::" + method)
                     or any(v.endswith("::" + method) for v in f.get("via", []))), None)
        hit = [f for f in frs if f["function"].endswith("::" + method)]
        # baseline: functions ranked by the uncovered lines charged to frontiers in them
        byfn = collections.Counter()
        for f in frs:
            byfn[f["function"]] += f["ref_lines"]
        base = next((i for i, (k, _) in enumerate(byfn.most_common(), 1)
                     if k.endswith("::" + method)), None)
        rows.append({"action": action, "method": method, "frontiers": len(frs),
                     "gap_lines": round(total, 1), "rank": rank, "baseline_rank": base,
                     "top": [f'{f["function"]} ({f["ref_lines"]:g})' for f in frs[:3]],
                     "share": round(sum(f["ref_lines"] for f in hit) / total, 2) if total else None})
        print(json.dumps(rows[-1]), flush=True)
    json.dump(rows, open(out / "knockout.json", "w"), indent=1)


if __name__ == "__main__":
    sys.exit(main())
