#!/usr/bin/env python3
"""Infection audit of raft-rs mutants (harness::audit, crates/drivers/raftrs/tests/audit.rs).

  audit.py [--target raftrs|paxos|kvs] record --dir DIR                 # clean code: walks, events, groups
  audit.py run --dir DIR --out OUT [--ids raftrs-001,...] [--shard K/N]
  audit.py report --out OUT [--coverage eval/raftrs/coverage.json] [--md FILE]

`run` applies each mutant's patch to vendor/raft-rs/src/raft.rs in place, builds the audit
test, replays the recorded walks (AUDIT_MODE=compare) and writes OUT/<id>.json; the file is
restored after each mutant, also on failure. A mutant that fails to build is recorded as
`unviable`; one whose replay panics, as `crashed`.

Needs SPOCK_BIN (and SPOCK_WALK_ARGS for weighted walks) only for `record`.
"""
import argparse
import json
import os
import subprocess
import sys
import time
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# target -> (driver package, frozen mutants)
TARGETS = {
    "raftrs": ("raftrs-driver", "eval/mutants/raftrs.json"),
    "paxos": ("paxos-driver", "eval/mutants/paxos.json"),
    "kvs": ("kvs-driver", "eval/mutants/kvs.json"),
}
TARGET = "raftrs"


def cargo(env_extra, timeout=None):
    # The eval's tests build in the dev profile, where arithmetic overflow panics; keep that
    # in the release build the audit uses, or an overflowing mutant reads as not infected.
    env = dict(os.environ, CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS="true", **env_extra)
    test = ["cargo", "test", "-q", "--release", "-p", TARGETS[TARGET][0], "--test", "audit", "--", "--ignored"]
    return subprocess.run(test, cwd=ROOT, env=env, capture_output=True, text=True, timeout=timeout)


def source(m):
    """The file a mutant's diff changes (its `---` line)."""
    return ROOT / m["change"]["diff"].splitlines()[0].removeprefix("--- ").strip()


def record(args):
    r = cargo({"AUDIT_MODE": "record", "AUDIT_DIR": str(Path(args.dir).resolve())})
    if r.returncode:
        sys.exit(r.stdout[-3000:] + r.stderr[-3000:])
    print(f"recorded into {args.dir}")


def apply(m):
    ch = m["change"]
    if ch["kind"] != "diff":
        raise SystemExit(f"{m['id']}: change kind {ch['kind']}")
    p = subprocess.run(["patch", "-s", "-p0", "--no-backup-if-mismatch", str(source(m))],
                       input=ch["diff"], text=True, capture_output=True, cwd=ROOT)
    return p.returncode == 0, p.stdout + p.stderr


def run(args):
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    mutants = json.loads((ROOT / TARGETS[TARGET][1]).read_text())["mutants"]
    if args.ids:
        want = set(args.ids.split(","))
        mutants = [m for m in mutants if m["id"] in want]
    if args.shard:
        k, n = map(int, args.shard.split("/"))
        mutants = [m for i, m in enumerate(mutants) if i % n == k - 1]
    originals = {}
    env = {"AUDIT_MODE": "compare", "AUDIT_DIR": str(Path(args.dir).resolve())}
    try:
        for m in mutants:
            if m["change"]["kind"] != "diff":
                continue
            src = source(m)
            originals.setdefault(src, src.read_text())
            dest = out / f"{m['id']}.json"
            if dest.exists():
                continue
            t0 = time.time()
            ok, why = apply(m)
            rec = {"id": m["id"], "name": m["name"]}
            if not ok:
                rec["class"] = "patch_failed"
                rec["why"] = why[-500:]
            else:
                tmp = out / f"{m['id']}.partial"
                try:
                    r = cargo(dict(env, AUDIT_OUT=str(tmp.resolve())), timeout=args.timeout)
                except subprocess.TimeoutExpired:
                    r = None
                if r is None:
                    rec["class"] = "timeout"
                elif tmp.exists():
                    rec.update(json.loads(tmp.read_text()))
                    tmp.unlink()
                elif "error[E" in r.stderr or "could not compile" in r.stderr:
                    rec["class"] = "unviable"
                else:
                    rec["class"] = "crashed"
                    rec["why"] = (r.stdout + r.stderr)[-1500:]
            src.write_text(originals[src])
            rec["seconds"] = round(time.time() - t0, 1)
            dest.write_text(json.dumps(rec, indent=1))
            print(f"{m['id']}: {rec['class']} ({rec['seconds']} s)", flush=True)
    finally:
        for src, text in originals.items():
            src.write_text(text)


def report(args):
    recs = {p.stem: json.loads(p.read_text()) for p in Path(args.out).glob("*-*.json")}
    cov = {}
    if args.coverage and Path(args.coverage).exists():
        cov = {m["id"]: m for m in json.loads(Path(args.coverage).read_text())["mutants"]}
    by = Counter((cov.get(i, {}).get("class", "?"), r["class"]) for i, r in recs.items())
    for (c, a), n in sorted(by.items()):
        print(f"{c:>14} {a:>10} {n}")
    hidden = Counter()
    for r in recs.values():
        if r["class"] == "hidden":
            for g in r.get("hidden_groups", {}):
                hidden[g.split(".", 2)[-1]] += 1
    print("hidden groups (mutants):")
    for g, n in hidden.most_common():
        print(f"  {g}: {n}")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    a = sub.add_parser("record")
    a.add_argument("--dir", required=True)
    a = sub.add_parser("run")
    a.add_argument("--dir", required=True)
    a.add_argument("--out", required=True)
    a.add_argument("--ids")
    a.add_argument("--shard")
    a.add_argument("--timeout", type=int, default=900)
    a = sub.add_parser("report")
    a.add_argument("--out", required=True)
    a.add_argument("--coverage")
    ap.add_argument("--target", default="raftrs", choices=sorted(TARGETS))
    args = ap.parse_args()
    global TARGET
    TARGET = args.target
    {"record": record, "run": run, "report": report}[args.cmd](args)


if __name__ == "__main__":
    main()
