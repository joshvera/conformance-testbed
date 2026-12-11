#!/usr/bin/env python3
"""Small tests of monitors.py (eval/monitor): the catches the experiment relies on, and that a
lossy pipeline cannot make a monitor raise a false alarm.

usage: python3 test_monitors.py   (exit 0 when all pass)
"""
import json
import os
import random
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))


def begin(node, inc, prev_last=None):
    b = {"v": 1, "run": f"{node}-{inc}", "seq": "0", "kind": "begin", "producer": node,
         "scope": "t", "incarnation": str(inc), "state": {}}
    if prev_last is not None:
        b["prev_last"] = str(prev_last)
    return b


def step(node, inc, seq, action, args, ops=None):
    e = {"action": action, "args": args}
    if ops:
        e["ops"] = ops
    return {"v": 1, "run": f"{node}-{inc}", "seq": str(seq), "kind": "step", "event": e}


def judge(logs):
    with tempfile.TemporaryDirectory() as d:
        for node, lines in logs.items():
            os.makedirs(os.path.join(d, node))
            with open(os.path.join(d, node, "events.jsonl"), "w") as f:
                f.write("".join((l if isinstance(l, str) else json.dumps(l)) + "\n" for l in lines))
        out = subprocess.run([sys.executable, os.path.join(HERE, "monitors.py"), d],
                             capture_output=True, text=True, check=True).stdout
    return json.loads(out)


def props(m):
    return sorted({v["property"] for v in m["violations"]})


def load(node, inc, seq, res):
    return step(node, inc, seq, "load", [], [{"op": "Storage.load", "on": node, "res": res}])


def test_divergent_commands_are_caught():
    """apply_uncommitted's shape: two replicas apply different commands at one index."""
    m = judge({"n1": [begin("n1", 0), step("n1", 0, 1, "apply", [5, 2, "a"])],
               "n2": [begin("n2", 0), step("n2", 0, 1, "apply", [5, 2, "b"])]})
    assert props(m) == ["applied_agree"], m


def test_wrong_term_is_caught():
    """append_twice_stale's shape: the same command applied under two terms."""
    m = judge({"n1": [begin("n1", 0), step("n1", 0, 1, "apply", [5, 2, "a"])],
               "n2": [begin("n2", 0), step("n2", 0, 1, "apply", [5, 3, "a"])]})
    assert props(m) == ["applied_agree"], m


def test_reapply_after_restart_is_not_an_alarm():
    m = judge({"n1": [begin("n1", 0), step("n1", 0, 1, "apply", [5, 2, "a"]),
                      begin("n1", 1, prev_last=1), step("n1", 1, 1, "apply", [5, 2, "a"])]})
    assert props(m) == [], m


def test_lost_vote_is_caught_only_when_the_tail_arrived():
    saved = step("n1", 0, 1, "save", [4, 2, 10, 10])
    lost = load("n1", 1, 1, [4, 0, 10, 10])
    whole = judge({"n1": [begin("n1", 0), saved, begin("n1", 1, prev_last=1), lost]})
    assert props(whole) == ["load_not_older"], whole
    # The save line was lost in the pipeline: the restart is a gap, not judged.
    torn = judge({"n1": [begin("n1", 0), begin("n1", 1, prev_last=1), lost]})
    assert props(torn) == [] and torn["restarts"]["judged"] == 0, torn


def test_no_judgement_across_a_gap():
    """A dropped line between two saves must not make the term look like it went down."""
    m = judge({"n1": [begin("n1", 0), step("n1", 0, 1, "save", [5, 1, 0, 0]),
                      step("n1", 0, 3, "save", [5, 1, 0, 0])]})
    assert props(m) == [], m


def test_lossy_pipeline_never_alarms():
    """A clean multi-node history, put through drops, duplicates and swaps, never alarms."""
    rng = random.Random(7)
    for trial in range(200):
        logs = {}
        for node in ("n1", "n2", "n3"):
            lines, seq, term = [begin(node, 0)], 0, 1
            for i in range(1, 30):
                if rng.random() < 0.2:
                    term += 1
                seq += 1
                lines.append(step(node, 0, seq, "save", [term, 1, i, i]))
                seq += 1
                lines.append(step(node, 0, seq, "apply", [i, 1, f"c{i}"]))
            if term > 1:
                seq += 1
                lines.append(step(node, 0, seq, "became_leader", [term * 10 + int(node[1]), node]))
            out = [lines[0]]
            for l in lines[1:]:
                if rng.random() < 0.1:
                    continue
                out.append(l)
                if rng.random() < 0.1:
                    out.append(l)
            for i in range(1, len(out) - 1):
                if rng.random() < 0.1:
                    out[i], out[i + 1] = out[i + 1], out[i]
            logs[node] = out
        m = judge(logs)
        assert props(m) == [], (trial, m)


def main():
    tests = [v for k, v in sorted(globals().items()) if k.startswith("test_")]
    for t in tests:
        t()
        print("ok", t.__name__)


if __name__ == "__main__":
    main()
