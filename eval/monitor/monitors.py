#!/usr/bin/env python3
"""F0021 rev 3 monitors over a cluster run's per-node logs (eval/monitor/PREREG.md).

Lattice monitors (any producer, any order, duplicates harmless):
  one_leader[term], one_vote[term, voter], applied_agree[index], append_agree[index, term].
Ordered monitors (one producer, sequence order, judged only on contiguous lines):
  term_monotone (within an incarnation), load_not_older (across a restart, only when the new
  incarnation's prev_last shows nothing was lost).

usage: monitors.py RUN_DIR   -> one JSON object on stdout
"""
import glob
import json
import os
import sys
from collections import defaultdict


def runs_of(path):
    """A producer's runs in order. Within a run, lines are taken in sequence order as the
    stream automaton of F0021 rev 3 takes them: a line at or below the high-water mark is a
    duplicate or a late arrival and is dropped; a line past the next expected seq opens a gap.
    Each kept line carries `after_gap`: whether a gap came just before it, so that no property
    is judged across it."""
    runs, cur = [], None
    malformed = 0
    with open(path, errors="replace") as f:
        for line in f:
            try:
                v = json.loads(line)
            except ValueError:
                malformed += 1
                if cur is not None:
                    cur["pending_gap"] = True
                continue
            if v["kind"] == "begin":
                cur = {"begin": v, "lines": [], "next": 1, "pending_gap": False, "last_gap_at": 0}
                runs.append(cur)
                continue
            seq = int(v["seq"])
            if seq < cur["next"]:
                continue
            gap = cur["pending_gap"] or seq != cur["next"]
            if gap:
                cur["last_gap_at"] = len(cur["lines"])
            cur["pending_gap"] = False
            cur["next"] = seq + 1
            cur["lines"].append((seq, v["event"], gap))
    return runs, malformed


def main():
    d = sys.argv[1]
    lattice = {k: defaultdict(set) for k in ("one_leader", "one_vote", "applied_agree", "append_agree")}
    first = {}
    violations = []
    restarts = {"judged": 0, "gap": 0}
    malformed_total = 0
    fired = defaultdict(int)

    def violate(prop, key, where, detail):
        k = (prop, json.dumps(key))
        if k not in first:
            first[k] = True
            violations.append({"property": prop, "key": key, "at": where, "detail": detail})

    for path in sorted(glob.glob(os.path.join(d, "n*", "events.jsonl"))):
        producer = os.path.basename(os.path.dirname(path))
        runs, malformed = runs_of(path)
        malformed_total += malformed
        prev = None
        for r in runs:
            b = r["begin"]
            # load_not_older: judge only if the previous incarnation reached us whole.
            load = next((e for _, e, _ in r["lines"] if e["action"] == "load"), None)
            if prev is not None and load is not None:
                saves = [i for i, (_, e, _) in enumerate(prev["lines"]) if e["action"] == "save"]
                last_save = prev["lines"][saves[-1]][1] if saves else None
                # The last save we saw is the last one made only if nothing after it was lost:
                # no gap after it, and the new incarnation's prev_last is the last seq we hold.
                continuous = (bool(saves) and prev["last_gap_at"] <= saves[-1]
                              and b.get("prev_last") == str(prev["next"] - 1))
                if continuous and last_save is not None:
                    restarts["judged"] += 1
                    st, sv, sc, sl = last_save["args"]
                    lt, lv, lc, ll = load["ops"][0]["res"]
                    bad = []
                    if lt < st:
                        bad.append("term")
                    if lt == st and sv != 0 and lv != sv:
                        bad.append("vote")
                    if ll < sl:
                        bad.append("last_index")
                    if lc < sc:
                        bad.append("commit")
                    if bad:
                        violate("load_not_older", producer, f"{b['run']}:1",
                                {"saved": last_save["args"], "loaded": load["ops"][0]["res"], "older": bad})
                elif last_save is not None:
                    restarts["gap"] += 1
            prev = r
            term = None
            for seq, e, gap in r["lines"]:
                a, args = e["action"], e.get("args")
                if gap:
                    term = None
                fired[a] += 1
                where = f"{b['run']}:{seq}"
                if a == "save":
                    if term is not None and args[0] < term:
                        violate("term_monotone", producer, where, {"from": term, "to": args[0]})
                    term = args[0]
                elif a == "became_leader":
                    t, node = args
                    s = lattice["one_leader"][t]
                    s.add(node)
                    if len(s) > 1:
                        violate("one_leader", t, where, sorted(s))
                elif a == "vote":
                    t, voter, cand = args
                    s = lattice["one_vote"][(t, voter)]
                    s.add(cand)
                    if len(s) > 1:
                        violate("one_vote", [t, voter], where, sorted(s))
                elif a == "apply":
                    i, t, data = args
                    if data == "":
                        continue
                    s = lattice["applied_agree"][i]
                    s.add((t, data))
                    if len(s) > 1:
                        violate("applied_agree", i, where, sorted(s))
                elif a == "append":
                    for i, t, data in args:
                        s = lattice["append_agree"][(i, t)]
                        s.add(data)
                        if len(s) > 1:
                            violate("append_agree", [i, t], where, sorted(s))

    panics, errors = [], 0
    for p in sorted(glob.glob(os.path.join(d, "n*", "stderr.log"))):
        with open(p, errors="replace") as f:
            for line in f:
                if "panicked" in line:
                    panics.append(line.strip()[:200])
                elif line.startswith(("ERRO", "CRIT")):
                    errors += 1
    out = {"violations": violations, "restarts": restarts, "malformed": malformed_total,
           "fired": dict(fired), "panics": panics[:5], "panic_count": len(panics), "raft_errors": errors}
    json.dump(out, sys.stdout)
    print()


if __name__ == "__main__":
    main()
