#!/usr/bin/env python3
"""Arm A of the raft-rs experiment: raft-rs's own tests, with Specular-style trace validation.

    arm_a.py check TRACE_DIR [--out FILE]
    arm_a.py run [--set machine|seeded] [--shard K/N] [--mutant ID ...]

`run` is Arm A on the frozen mutants (eval/mutants/raftrs*.json): in a scratch copy of the
repository, for the clean code and then each mutant, `cargo test -p raft -p raft-harness`
with the instrumentation on, then `check` on the runs that matched on the clean code. A
mutant is killed by the tests when a test fails (or the suite times out: 5 times the clean
time plus 300 s, reported `timeout`, not counted), and by trace validation when a run that
matched on the clean code no longer matches or breaks an invariant. One JSON line per
mutant goes to eval/raftrs/arm_a/SET-K-of-N.jsonl.

Checks every run the instrumented harness wrote (vendor/raft-rs/harness/src/spock_trace.rs)
against specs/raftrs/raftrs.spock with `spock trace`, the model its .meta.json names. A run
counts only if it is complete (nothing the model can't see happened in the network) and a
behaviour of the model matches all of it; action coverage is counted only from those runs
(Specular's trace-coverage rules: an action is covered when a matched run takes it).
Prints one JSON object: per run its verdict, and the coverage.
"""
import json, os, subprocess, sys, glob

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SPEC = os.path.join(ROOT, "specs/raftrs/raftrs.spock")
ACTIONS = ["State::campaign", "State::beat", "State::propose", "State::transfer",
           "State::deliver", "State::drop"]


def spock():
    return os.environ.get("SPOCK_BIN", "spock")


def check(trace_dir):
    runs = {}
    for meta_path in sorted(glob.glob(os.path.join(trace_dir, "*.meta.json"))):
        name = os.path.basename(meta_path)[: -len(".meta.json")]
        meta = json.load(open(meta_path))
        r = {"test": meta["test"], "model": meta.get("model"), "lines": meta.get("lines", 0)}
        if not meta.get("model"):
            r["verdict"] = "unmodelled"
            r["why"] = meta.get("unmodelled")
        elif meta.get("broken"):
            r["verdict"] = "incomplete"
            r["why"] = meta["broken"]
        else:
            path = os.path.join(trace_dir, name + ".jsonl")
            env = dict(os.environ, SPOCK_VM="1")
            p = subprocess.run([spock(), "trace", SPEC, path, "--model", meta["model"], "--json"],
                               capture_output=True, text=True, env=env)
            try:
                out = json.loads(p.stdout)
            except ValueError:
                out = {"outcome": {"kind": "error", "message": p.stderr[-400:]}}
            kind = out.get("outcome", {}).get("kind")
            r["exit"] = p.returncode
            r["verdict"] = {0: "matches", 14: "rejected", 12: "violated", 13: "violated"}.get(
                p.returncode, "error")
            if r["verdict"] != "matches":
                r["why"] = (out.get("outcome", {}).get("message") or kind or p.stderr[-300:])
                r["at"] = out.get("matched")
            r["actions"] = sorted(set(l["action"] for l in out.get("behavior", []) if l.get("action")))
        runs[name] = r
    accepted = [r for r in runs.values() if r["verdict"] == "matches"]
    covered = sorted(set(a for r in accepted for a in r.get("actions", [])))
    summary = {
        "runs": len(runs),
        "by_verdict": {v: sum(1 for r in runs.values() if r["verdict"] == v)
                       for v in sorted(set(r["verdict"] for r in runs.values()))},
        "accepted_tests": sorted(set(r["test"] for r in accepted)),
        "covered": covered,
        "action_coverage": f"{len([a for a in ACTIONS if a in covered])}/{len(ACTIONS)}",
    }
    return {"summary": summary, "runs": runs}


def scratch_copy(dest):
    import shutil
    files = subprocess.run(["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                           cwd=ROOT, capture_output=True, check=True).stdout.split(b"\0")
    for f in files:
        if not f:
            continue
        rel = f.decode()
        to = os.path.join(dest, rel)
        os.makedirs(os.path.dirname(to), exist_ok=True)
        shutil.copy2(os.path.join(ROOT, rel), to)


def memory_cap():
    """A mutant that allocates without bound fails its own tests instead of taking the
    machine down: 6 GB of address space per process."""
    import resource
    cap = 6 << 30
    resource.setrlimit(resource.RLIMIT_AS, (cap, cap))


def suite(dest, target_dir, trace_dir, limit):
    """Runs raft-rs's tests in `dest`; (status, failed tests, seconds)."""
    import shutil, time
    shutil.rmtree(trace_dir, ignore_errors=True)
    os.makedirs(trace_dir)
    env = dict(os.environ, CARGO_TARGET_DIR=target_dir, SPOCK_TRACE_DIR=trace_dir)
    build = subprocess.run(["cargo", "test", "-q", "-p", "raft", "-p", "raft-harness", "--no-run"],
                           cwd=dest, env=env, capture_output=True, text=True)
    if build.returncode != 0:
        return "unviable", [], 0.0
    started = time.time()
    import signal
    p = subprocess.Popen(["cargo", "test", "-q", "-p", "raft", "-p", "raft-harness",
                          "--no-fail-fast"], cwd=dest, env=env, stdout=subprocess.PIPE,
                         stderr=subprocess.STDOUT, text=True, start_new_session=True,
                         preexec_fn=memory_cap)
    try:
        stdout, _ = p.communicate(timeout=limit)
    except subprocess.TimeoutExpired:
        # cargo, the test binaries and anything they started share the session's group.
        os.killpg(p.pid, signal.SIGKILL)
        p.communicate()
        return "timeout", [], time.time() - started
    p.stderr = ""
    p.stdout = stdout
    out = p.stdout + p.stderr
    failed = sorted(set(l.split()[1] for l in out.splitlines()
                        if l.startswith("test ") and l.rstrip().endswith("FAILED")))
    failed += sorted(set(l.strip() for l in out.splitlines() if l.startswith("    ") and "::" in l
                         and l.strip().split("::")[0] in ("integration_cases", "failpoints_cases",
                                                          "raft_log", "tracker", "util")))
    status = "pass" if p.returncode == 0 else "fail"
    if status == "fail" and not failed:
        failed = ["(suite failed: " + out.strip().splitlines()[-1][:200] + ")"] if out.strip() else []
    return status, sorted(set(failed)), time.time() - started


def apply(dest, mutant, original):
    path = os.path.join(dest, "vendor/raft-rs/src/raft.rs")
    open(path, "w").write(original)
    ch = mutant["change"]
    if ch["kind"] == "replace":
        if original.count(ch["from"]) != 1:
            return False
        open(path, "w").write(original.replace(ch["from"], ch["to"]))
        return True
    p = subprocess.run(["patch", "--silent", "--forward", "--no-backup-if-mismatch", "-r", "-", path],
                       input=ch["diff"], text=True, capture_output=True)
    return p.returncode == 0


def run(args):
    import time
    which = args[args.index("--set") + 1] if "--set" in args else "machine"
    k, n = (map(int, args[args.index("--shard") + 1].split("/")) if "--shard" in args else (1, 1))
    only = [a for a in args[args.index("--mutant") + 1:] if not a.startswith("--")] \
        if "--mutant" in args else None
    frozen = json.load(open(os.path.join(ROOT, "eval/mutants",
                                         "raftrs.json" if which == "machine" else "raftrs-seeded.json")))
    mutants = [m for i, m in enumerate(frozen["mutants"]) if i % n == k - 1]
    if only:
        mutants = [m for m in mutants if m["id"] in only]
    base = os.environ.get("ARM_A_SCRATCH", "/tmp/arm-a")
    dest, target = os.path.join(base, "tree"), os.path.join(base, "target")
    import shutil
    shutil.rmtree(dest, ignore_errors=True)
    scratch_copy(dest)
    original = open(os.path.join(dest, "vendor/raft-rs/src/raft.rs")).read()
    out_dir = os.path.join(ROOT, "eval/raftrs/arm_a")
    os.makedirs(out_dir, exist_ok=True)
    out = open(os.path.join(out_dir, f"{which}-{k}-of-{n}.jsonl"), "w")

    def emit(rec):
        out.write(json.dumps(rec) + "\n")
        out.flush()
        print(json.dumps({x: rec.get(x) for x in ("id", "tests", "trace_kill", "seconds")}), flush=True)

    status, failed, secs = suite(dest, target, os.path.join(base, "traces-clean"), None)
    clean = check(os.path.join(base, "traces-clean"))
    matched = sorted(name for name, r in clean["runs"].items() if r["verdict"] == "matches")
    emit({"id": "clean", "tests": status, "failed": failed, "seconds": secs,
          "summary": clean["summary"], "matched_runs": matched})
    if status != "pass":
        sys.exit("the clean suite fails")
    limit = 5 * secs + 300
    for m in mutants:
        rec = {"id": m["id"], "name": m["name"]}
        if not m.get("viable", True):
            rec["tests"] = "unviable"
            emit(rec)
            continue
        if not apply(dest, m, original):
            rec["tests"] = "does_not_apply"
            emit(rec)
            continue
        tdir = os.path.join(base, "traces")
        status, failed, secs = suite(dest, target, tdir, limit)
        rec.update(tests=status, failed=failed, seconds=secs)
        if status in ("pass", "fail"):
            got = check(tdir)["runs"]
            lost = {name: (got.get(name, {}).get("verdict", "missing"), str(got.get(name, {}).get("why", ""))[:200])
                    for name in matched if got.get(name, {}).get("verdict") != "matches"}
            rec["trace_kill"] = bool(lost)
            rec["traces_lost"] = lost
        emit(rec)
    open(os.path.join(dest, "vendor/raft-rs/src/raft.rs"), "w").write(original)


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "check":
        result = check(sys.argv[2])
        if "--out" in sys.argv:
            json.dump(result, open(sys.argv[sys.argv.index("--out") + 1], "w"), indent=1)
        print(json.dumps(result["summary"], indent=1))
    elif len(sys.argv) >= 2 and sys.argv[1] == "run":
        run(sys.argv[2:])
    else:
        sys.exit(__doc__)
