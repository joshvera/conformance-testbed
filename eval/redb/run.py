#!/usr/bin/env python3
"""redb case study for F0014 (effects): redb's StorageBackend as the model's `Disk` interface.

usage: run.py clean OUT.json [--walks N] [--steps S] [--jobs J] [--model walk|strict] [--seed0 K]
       run.py faults OUT.json [--walks N] [--steps S] [--jobs J] [--faults a,b]

`clean` replays seeded walks (crates/drivers/redb/tests/replay.rs `walks_conform`) against
unmodified redb and counts the trace lines, their `Disk.io` operations, the power losses, and
the walks `spock trace` rejects. Under `--model walk` (the Reorder disk) each rejection is a
false rejection: nothing is seeded. Under `--model strict` (a disk that loses every unsynced
write) rejections are expected wherever a power loss kept a write the strict disk would have
lost: the handler substitution the paper describes. `faults` runs the same walks under each
seeded fault (`REDB_FAULT`, crates/drivers/redb/src/fault.rs) and records whether some walk fails,
how, and at which line. Needs `$SPOCK_BIN` (the F0014 Spock) and a release build of the test
(`cargo test --release -p redb-driver --test replay --no-run`): the newest one, or
`$REDB_REPLAY_BIN` (for redb 4.1.0, a build with `--no-default-features --features v4`).
Knobs the test reads pass through: REDB_CHECK=0, REDB_OPS=0, REDB_BIG.

Exit status: 1 when a walk batch panicked; under `clean --model walk`, when any walk is
rejected (a false rejection); under `faults`, when a fault no walk catches is not listed in
`--expect-missed`, or a listed one is caught (so the list only shrinks). The default-cache
run misses `read_stale` (eval/redb/README.md), so that run passes `--expect-missed read_stale`.
"""
import argparse, concurrent.futures as cf, glob, json, os, re, subprocess, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
LINE = re.compile(r"walk (\d+): (\d+) steps  (.*)  \(op lines so far \d+; ops (\d+), lines with ops (\d+), power losses (\d+)\)$")


def binary():
    if os.environ.get("REDB_REPLAY_BIN"):
        return os.environ["REDB_REPLAY_BIN"]
    # Cargo puts test binaries in deps/ or, with the newer build-dir layout, under build/.
    patterns = ("target/release/deps/replay-*", "target/release/build/redb-driver/*/out/replay-*")
    bins = [b for p in patterns for b in glob.glob(os.path.join(ROOT, p))
            if not b.endswith(".d") and os.access(b, os.X_OK)]
    if not bins:
        raise SystemExit("no replay test binary: run `cargo test --release -p redb-driver --test replay "
                         "--no-run`, or set REDB_REPLAY_BIN")
    return max(bins, key=os.path.getmtime)


def faults():
    src = open(os.path.join(ROOT, "crates/drivers/redb/src/fault.rs")).read()
    return re.findall(r'Fault::\w+ => "([a-z0-9_]+)"', src)


def classify(v):
    if v == "pass":
        return "pass"
    if v.startswith("FAIL: refused"):
        return "refused"
    if '"kind":"ops"' in v:
        # A step's reads (`Disk.reads`) or its writes and syncs (`Disk.io`).
        return "reads" if re.search(r'"ops":\[\["Disk\.reads', v) else "ops"
    if '"kind":"diverges"' in v:
        return "state"
    return "other"


def run(model, seed0, walks, steps, fault=None, cache=None):
    env = dict(os.environ, REDB_MODEL=model, REDB_SEED0=str(seed0), REDB_WALKS=str(walks),
               REDB_STEPS=str(steps), REDB_FAULT=fault or "", HARNESS_PARTIAL_FIELDS="1",
               REDB_CACHE=str(cache or ""))
    t = time.time()
    p = subprocess.run([binary(), "walks_conform", "--nocapture", "--test-threads", "1"],
                       cwd=os.path.join(ROOT, "crates/drivers/redb"), env=env,
                       capture_output=True, text=True, timeout=7200)
    out = []
    for l in p.stderr.splitlines():
        m = LINE.match(l)
        if m:
            v = m.group(3)
            line = re.search(r'"line":(\d+)', v)
            out.append({"seed": int(m.group(1)), "steps": int(m.group(2)), "verdict": classify(v),
                        "line": int(line.group(1)) if line else None, "ops": int(m.group(4)),
                        "busy": int(m.group(5)), "lost": int(m.group(6)), "detail": v[:400]})
    panic = None if out or p.returncode == 0 else p.stderr[-2000:]
    return {"model": model, "fault": fault, "cache": cache, "seed0": seed0, "walks": out,
            "seconds": round(time.time() - t, 1), "exit": p.returncode, "panic": panic}


def totals(walks):
    return {"walks": len(walks), "lines": sum(w["steps"] for w in walks),
            "ops": sum(w["ops"] for w in walks), "lines_with_ops": sum(w["busy"] for w in walks),
            "power_losses": sum(w["lost"] for w in walks)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["clean", "faults"])
    ap.add_argument("out")
    ap.add_argument("--walks", type=int, default=400)
    ap.add_argument("--steps", type=int, default=60)
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--chunk", type=int, default=25)
    ap.add_argument("--model", default="walk")
    ap.add_argument("--seed0", type=int, default=0)
    ap.add_argument("--faults", default="")
    ap.add_argument("--expect-missed", default="",
                    help="comma-separated faults this run is known to miss; any other miss fails")
    ap.add_argument("--cache", type=int, default=None,
                    help="redb's cache size in bytes (REDB_CACHE); small, e.g. 16384, makes redb "
                         "write back pages early and read back pages it wrote")
    a = ap.parse_args()
    if a.mode == "clean":
        tasks = [(a.model, a.seed0 + s, min(a.chunk, a.walks - s), a.steps, None, a.cache)
                 for s in range(0, a.walks, a.chunk)]
    else:
        tasks = [("walk", a.seed0 + s, min(a.chunk, a.walks - s), a.steps, f, a.cache)
                 for f in (a.faults.split(",") if a.faults else faults())
                 for s in range(0, a.walks, a.chunk)]
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        results = list(ex.map(lambda t: run(*t), tasks))
    if a.mode == "clean":
        walks = [w for r in results for w in r["walks"]]
        summary = dict(totals(walks), model=a.model, cache=a.cache,
                       rejected=[w for w in walks if w["verdict"] != "pass"],
                       broken=[{"seed0": r["seed0"], "panic": r["panic"]} for r in results if r["panic"]])
    else:
        by = {}
        for r in results:
            v = by.setdefault(r["fault"], {"walks_failed": 0, "walks": 0, "how": {}, "first": None,
                                           "panic": None})
            failed = [w for w in r["walks"] if w["verdict"] != "pass"]
            v["walks_failed"] += len(failed)
            v["walks"] += len(r["walks"])
            for w in failed:
                v["how"][w["verdict"]] = v["how"].get(w["verdict"], 0) + 1
            v["first"] = v["first"] or (failed[0] if failed else None)
            v["panic"] = v["panic"] or r["panic"]
        for v in by.values():
            v["caught"] = v["walks_failed"] > 0
            # Caught by the trace: some walk the trace rejects (not only redb refusing).
            v["by_trace"] = any(k != "refused" for k in v["how"])
        summary = {"faults": len(by), "caught": sum(v["caught"] for v in by.values()),
                   "by_trace": sum(v["by_trace"] for v in by.values()), "cache": a.cache,
                   "broken": [f for f, v in by.items() if v["panic"]], "by_fault": by}
    json.dump({"summary": summary, "runs": results}, open(a.out, "w"), indent=1)
    print(json.dumps({k: v for k, v in summary.items() if k not in ("by_fault", "rejected")}, indent=1))
    if a.mode == "clean":
        print("rejected:", len(summary["rejected"]))
    else:
        for f, v in summary["by_fault"].items():
            print(f"{f:28} {'CAUGHT' if v['caught'] else 'missed'}  {v['walks_failed']}/{v['walks']} {v['how']}")
    problems = problems_of(a, summary)
    for p in problems:
        print("problem:", p)
    return 1 if problems else 0


def problems_of(a, summary):
    out = [f"panic in {b}" for b in summary["broken"]]
    if a.mode == "clean":
        if a.model == "walk" and summary["rejected"]:
            out.append(f"{len(summary['rejected'])} walks rejected under the Reorder disk: false rejections")
        return out
    expect = {f for f in a.expect_missed.split(",") if f}
    for f, v in summary["by_fault"].items():
        if not v["caught"] and f not in expect:
            out.append(f"{f}: no walk caught it")
        if v["caught"] and f in expect:
            out.append(f"{f}: caught, drop it from --expect-missed")
    out += [f"{f}: in --expect-missed but not run" for f in sorted(expect - set(summary["by_fault"]))]
    return out


if __name__ == "__main__":
    raise SystemExit(main())
