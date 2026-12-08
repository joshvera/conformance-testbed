#!/usr/bin/env python3
"""raft-rs case study for F0014 (effects): MemStorage as the model's `Storage` interface.

usage: run.py clean OUT.json [--walks N] [--steps S] [--jobs J] [--models a,b]
       run.py faults OUT.json [--walks N] [--steps S] [--jobs J]

`clean` replays seeded walks of each instance's model against unmodified raft-rs and counts
the trace lines that carry `Storage` operations (save after each input, load on restart) and
the walks `spock trace` rejects (each a false rejection: nothing is seeded). `faults` runs the
same with each seeded storage fault (`RAFTRS_FAULT`, crates/drivers/raftrs FAULTS) and records
whether some walk fails, how (the operations differ, a state differs, an input the model
takes is refused), and at which line. Needs `$SPOCK_BIN` (the F0014 Spock) and a release
build of the replay test (`cargo test --release -p raftrs-driver --test replay --no-run`).
"""
import argparse, concurrent.futures as cf, glob, json, os, re, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
MODELS = ["wide_restart", "wide_forward", "wide_no_pre_vote", "wide_skip_bcast", "wide_lease",
          "wide_conf", "wide_snap", "wide_group", "wide_inflight", "wide_config", "wide_async",
          "wide_batch", "wide_fetch", "wide_persist", "wide_multi"]
FAULTS = {
    # fault: the model whose walks reach the code it changes
    "skip_snapshot": "wide_snap", "append_drop_last": "wide_restart",
    "append_skip_odd": "wide_restart", "append_twice_stale": "wide_restart",
    "append_bump_term": "wide_restart", "hs_skip": "wide_restart", "hs_no_vote": "wide_restart",
    "hs_term_minus": "wide_restart", "hs_old_commit": "wide_restart",
    "commit_skip": "wide_restart", "commit_plus": "wide_restart", "commit_zero": "wide_restart",
    "compact_minus": "wide_snap", "compact_skip": "wide_snap", "compact_plus": "wide_snap",
    "restart_fresh": "wide_restart", "restart_drop_vote": "wide_restart",
    "restart_truncate": "wide_restart", "restart_commit_zero": "wide_restart",
    "restart_term_zero": "wide_restart", "conf_skip": "wide_snap", "snapshot_then_old": "wide_snap",
}

def binary():
    bins = [b for b in glob.glob(os.path.join(ROOT, "target/release/deps/replay-*")) if not b.endswith(".d")]
    return max(bins, key=os.path.getmtime)

def run(model, seed0, walks, steps, fault=None):
    env = dict(os.environ, RAFTRS_MODEL=model, RAFTRS_SEED0=str(seed0), RAFTRS_WALKS=str(walks),
               RAFTRS_STEPS=str(steps), RAFTRS_PROBES="0", HARNESS_DETAIL="2000",
               RAFTRS_FAULT=fault or "")
    t = time.time()
    p = subprocess.run([binary(), "walks_conform", "--nocapture", "--test-threads", "1"],
                       cwd=os.path.join(ROOT, "crates/drivers/raftrs"), env=env,
                       capture_output=True, text=True, timeout=3600)
    out = []
    lines = 0
    for l in p.stderr.splitlines():
        m = re.match(r"walk (\d+): (\d+) steps  (pass|FAIL: .*?|[A-Za-z].*?)  \(op lines so far (\d+)\)$", l)
        if m:
            lines = int(m.group(4))
            v = m.group(3)
            kind = "pass" if v == "pass" else classify(v)
            line = re.search(r'"line":(\d+)', v)
            out.append({"seed": int(m.group(1)), "verdict": kind,
                        "line": int(line.group(1)) if line else None, "detail": v[:300]})
    return {"model": model, "fault": fault, "walks": out, "op_lines": lines,
            "seconds": round(time.time() - t, 1), "exit": p.returncode}

def classify(v):
    if '"kind":"ops"' in v:
        return "ops"
    if v.startswith("FAIL: refused") or "refused" in v[:40]:
        return "refused"
    if '"kind":"diverges"' in v:
        return "state"
    return "other"

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["clean", "faults"])
    ap.add_argument("out")
    ap.add_argument("--walks", type=int, default=35)
    ap.add_argument("--steps", type=int, default=200)
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--chunk", type=int, default=7)
    ap.add_argument("--models", default=",".join(MODELS))
    a = ap.parse_args()
    tasks = []
    if a.mode == "clean":
        for m in a.models.split(","):
            for s in range(0, a.walks, a.chunk):
                tasks.append((m, s, min(a.chunk, a.walks - s), a.steps, None))
    else:
        for f, m in FAULTS.items():
            tasks.append((m, 0, a.walks, a.steps, f))
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        results = list(ex.map(lambda t: run(*t), tasks))
    if a.mode == "clean":
        walks = [w for r in results for w in r["walks"]]
        summary = {"walks": len(walks), "op_lines": sum(r["op_lines"] for r in results),
                   "rejected": [dict(w, model=r["model"]) for r in results for w in r["walks"] if w["verdict"] != "pass"]}
    else:
        summary = {}
        for r in results:
            failed = [w for w in r["walks"] if w["verdict"] != "pass"]
            summary[r["fault"]] = {"model": r["model"], "caught": bool(failed),
                                   "walks_failed": len(failed), "walks": len(r["walks"]),
                                   "first": failed[0] if failed else None}
        summary = {"faults": len(results), "caught": sum(v["caught"] for v in summary.values()),
                   "by_fault": summary}
    # SPOCK_WALK_ARGS (e.g. "--weight deliver=12 --weight propose=3 --weight tick=3") shapes
    # the walks; uniform walks rarely elect a leader, so log and commit faults stay unreached.
    summary["walk_args"] = os.environ.get("SPOCK_WALK_ARGS", "")
    json.dump({"summary": summary, "runs": results}, open(a.out, "w"), indent=1)
    print(json.dumps({k: v for k, v in summary.items() if k != "by_fault"}, indent=1))

if __name__ == "__main__":
    main()
