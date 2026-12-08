#!/usr/bin/env python3
"""Which reference tests kill each mutant: the feature a mutant belongs to, for gapmap.py.

    killtests.py --copy DIR --mutants eval/mutants/raftrs.json --ids ID... --out FILE.jsonl
                 [--cmd "cargo test -p raft -p raft-harness --no-fail-fast"]

In a scratch copy of the repository (DIR), applies each mutant's diff, runs the reference
suite, records the failing tests ({"id", "rc", "failed": [...]}), and restores the file.
Line coverage cannot say which feature a mutant in shared code needs (the code runs in every
test); the test that kills it can.
"""
import argparse, json, os, pathlib, re, signal, subprocess, sys

FAIL = re.compile(r"^test (\S+) \.\.\. FAILED$", re.M)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--copy", required=True)
    ap.add_argument("--mutants", required=True)
    ap.add_argument("--ids", nargs="+", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--cmd", default="cargo test --release -p raft -p raft-harness --no-fail-fast")
    ap.add_argument("--timeout", type=int, default=180, help="seconds per mutant, build included")
    a = ap.parse_args()
    ms = {m["id"]: m for m in json.load(open(a.mutants))["mutants"]}
    done = set()
    if pathlib.Path(a.out).exists():
        done = {json.loads(l)["id"] for l in open(a.out)}
    for i in a.ids:
        if i in done:
            continue
        diff = ms[i]["change"]["diff"]
        path = pathlib.Path(a.copy, diff.split("\n", 1)[0][4:].strip())
        orig = path.read_text()
        p = subprocess.run(["patch", "-p0", "-s", "-o", "-", str(path)], input="\n".join(
            [l if not l.startswith("+++") else "+++ " + str(path) for l in
             ["--- " + str(path)] + diff.split("\n")[1:]]), capture_output=True, text=True)
        if p.returncode:
            rec = {"id": i, "rc": None, "failed": [], "error": p.stderr[-300:]}
        else:
            path.write_text(p.stdout)
            # its own process group, so a timeout also stops a test binary stuck in a loop
            proc = subprocess.Popen(a.cmd.split(), cwd=a.copy, stdout=subprocess.PIPE,
                                    stderr=subprocess.DEVNULL, text=True, start_new_session=True)
            try:
                out, _ = proc.communicate(timeout=a.timeout)
                rec = {"id": i, "rc": proc.returncode, "failed": sorted(set(FAIL.findall(out)))}
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.communicate()
                rec = {"id": i, "rc": "timeout", "failed": []}
            finally:
                path.write_text(orig)
        with open(a.out, "a") as f:
            f.write(json.dumps(rec) + "\n")
        print(i, rec["rc"], len(rec["failed"]), flush=True)


if __name__ == "__main__":
    sys.exit(main())
