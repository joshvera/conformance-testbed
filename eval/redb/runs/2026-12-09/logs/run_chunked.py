#!/usr/bin/env python3
"""Drive eval/redb/run.py's `run` for a `clean` campaign, appending each chunk's result to
OUT.parts.jsonl as it finishes (so a dead Mac keeps the finished chunks), and resuming from
that file. At the end writes OUT.json exactly as `run.py clean` does."""
import argparse, concurrent.futures as cf, importlib.util, json, os, re, subprocess, sys, threading, time

RUN_PY = sys.argv[1]
spec = importlib.util.spec_from_file_location("redb_run", RUN_PY)
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

ap = argparse.ArgumentParser()
ap.add_argument("run_py")
ap.add_argument("out")
ap.add_argument("--walks", type=int, default=400)
ap.add_argument("--steps", type=int, default=60)
ap.add_argument("--jobs", type=int, default=os.cpu_count())
ap.add_argument("--chunk", type=int, default=25)
ap.add_argument("--model", default="walk")
ap.add_argument("--seed0", type=int, default=0)
a = ap.parse_args()

parts = a.out + ".parts.jsonl"
done = {}
if os.path.exists(parts):
    for l in open(parts):
        if l.strip():
            r = json.loads(l)
            done[r["seed0"]] = r
tasks = [(a.model, a.seed0 + s, min(a.chunk, a.walks - s), a.steps, None, None)
         for s in range(0, a.walks, a.chunk)]
todo = [t for t in tasks if t[1] not in done]
print(f"{len(tasks)} chunks, {len(done)} already done, {len(todo)} to run", flush=True)
lock = threading.Lock()
WALK = re.compile(r"^walk (\d+): ")


def run_full(model, seed0, walks, steps, fault=None, cache=None):
    """m.run, plus REDB_TRACE so each walk keeps its actions; for each walk that is not a pass,
    the full verdict text and the action of the trace line it diverges at (line L is the
    L-1th step: line 1 is the initial observation; a line past the steps is the audit line)."""
    env = dict(os.environ, REDB_MODEL=model, REDB_SEED0=str(seed0), REDB_WALKS=str(walks),
               REDB_STEPS=str(steps), REDB_FAULT=fault or "", HARNESS_PARTIAL_FIELDS="1",
               REDB_CACHE=str(cache or ""), REDB_TRACE="1")
    t = time.time()
    p = subprocess.run([m.binary(), "walks_conform", "--nocapture", "--test-threads", "1"],
                       cwd=os.path.join(m.ROOT, "crates/drivers/redb"), env=env,
                       capture_output=True, text=True, timeout=14400)
    out, acts = [], []
    for l in p.stderr.splitlines():
        mm = m.LINE.match(l)
        if mm:
            v = mm.group(3)
            line = re.search(r'"line":(\d+)', v)
            line = int(line.group(1)) if line else None
            w = {"seed": int(mm.group(1)), "steps": int(mm.group(2)), "verdict": m.classify(v),
                 "line": line, "ops": int(mm.group(4)), "busy": int(mm.group(5)),
                 "lost": int(mm.group(6)), "detail": v[:400]}
            if w["verdict"] != "pass":
                w["full"] = v
                w["actions"] = acts
                if line is not None:
                    w["at"] = acts[line - 2] if 0 <= line - 2 < len(acts) else (
                        "Audit" if line - 2 == len(acts) else f"?line{line}/{len(acts)}")
            out.append(w)
            acts = []
        elif l.startswith("State::") and not WALK.match(l):
            acts.append(l.split(" ", 1)[0])
    panic = None if out or p.returncode == 0 else p.stderr[-2000:]
    return {"model": model, "fault": fault, "cache": cache, "seed0": seed0, "walks": out,
            "seconds": round(time.time() - t, 1), "exit": p.returncode, "panic": panic}


def go(t):
    r = run_full(*t)
    with lock, open(parts, "a") as f:
        f.write(json.dumps(r) + "\n")
        f.flush()
        os.fsync(f.fileno())
        done[r["seed0"]] = r
        print(f"chunk seed0={r['seed0']} walks={len(r['walks'])} {r['seconds']}s exit={r['exit']} "
              f"({len(done)}/{len(tasks)})", flush=True)
    return r


with cf.ThreadPoolExecutor(a.jobs) as ex:
    list(ex.map(go, todo))
results = [done[t[1]] for t in tasks]
walks = [w for r in results for w in r["walks"]]
summary = dict(m.totals(walks), model=a.model, cache=None,
               rejected=[w for w in walks if w["verdict"] != "pass"],
               broken=[{"seed0": r["seed0"], "panic": r["panic"]} for r in results if r["panic"]])
json.dump({"summary": summary, "runs": results}, open(a.out, "w"), indent=1)
print(json.dumps({k: v for k, v in summary.items() if k != "rejected"}, indent=1))
print("rejected:", len(summary["rejected"]))
