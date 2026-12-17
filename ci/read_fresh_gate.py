#!/usr/bin/env python3
"""Fail-closed gates of the hosted read freshness jobs (issue 59), over the structured lines
`crates/drivers/raftrs/tests/read_fresh.rs` prints. Nothing here counts text matches: every
decision reads a JSON field, and a missing line is a failure.

  read_fresh_gate.py controls LOG RC          the named control tests all ran and passed
  read_fresh_gate.py strict LOG RC WALKS      READ-WALK / READ-SUMMARY lines of the strict walks
  read_fresh_gate.py ledger LOG RC WALKS      the READ-LEDGER line of the driver's own oracle
  read_fresh_gate.py settings TEXT KEY        one setting of the dispatch input widen_local, every token checked

Exit 0 only when every check holds.
"""

import json
import re
import sys

CONTROLS = (
    "pins_r01_stale_answers_at_a_deposed_leader",
    "pins_fresh_context_stays_pending",
    "pins_reuse_after_completion_is_fresh",
    "asks_are_recorded_only_where_the_node_accepts_the_read",
    "pins_reuse_alone_is_stale_for_the_reused_context_only",
    "a_stale_answer_with_no_reuse_is_a_defect",
    "r01_is_red_for_the_unique_context_invariant_through_y",
    "r01_without_y_is_red_for_read_commit_alone",
    "fresh_context_is_green",
    "reuse_after_completion_is_green",
)
# raft-rs's own abort at a removed leader (R-05): a known bug, counted apart from passes.
KNOWN_ABORT = "raft.rs:966"


def lines(path: str, tag: str) -> list[dict]:
    out = []
    for line in open(path, errors="replace").read().splitlines():
        if line.startswith(tag + " "):
            out.append(json.loads(line[len(tag) + 1 :]))
    return out


def controls(log: str, rc: int) -> list[str]:
    problems = []
    text = open(log, errors="replace").read()
    if rc != 0:
        problems.append(f"cargo test exited {rc}")
    results = dict(re.findall(r"^test (\S+) \.\.\. (\w+)$", text, re.M))
    for name in CONTROLS:
        if results.get(name) != "ok":
            problems.append(f"control {name}: {results.get(name, 'did not run')}")
    extra = sorted(set(results) - set(CONTROLS))
    if extra:
        problems.append(f"unexpected tests ran: {extra}")
    return problems


def strict(log: str, rc: int, walks: int) -> list[str]:
    problems = []
    if walks < 1:
        problems.append(f"{walks} walks requested: the gate would pass on nothing")
    rows = lines(log, "READ-WALK")
    summary = lines(log, "READ-SUMMARY")
    if len(rows) != walks or len({r["seed"] for r in rows}) != walks:
        problems.append(f"{len(rows)} walk lines for {len({r['seed'] for r in rows})} seeds, expected {walks}")
    if len(summary) != 1:
        problems.append(f"{len(summary)} summary lines, expected 1: the experiment did not finish")
    elif summary[0]["walks"] != walks or summary[0]["errors"] != 0:
        problems.append(f"summary {summary[0]}")
    elif summary[0]["requests"] < 1:
        problems.append("no walk had a read request accepted: the oracle was never exercised")
    hazard, defect, aborts, issue81, other = [], [], [], [], []
    for r in rows:
        v = r["verdict"]
        if v == "pass":
            continue
        kind = r.get("kind")
        if v == "fail" and kind in ({"violated": "State::read_commit"}, {"violated": "State::read_commit_unique"}):
            # R-01 hits, probed or not, are informational: the reused-context hazard, which
            # read_commit_unique also reports when a stale answer's own context was used once
            # (collateral of the reused one). With no context reused anywhere in the walk it is
            # a defect.
            (hazard if r["reused"] else defect).append(r["seed"])
        elif v == "panic" and r["site"].endswith(KNOWN_ABORT):
            aborts.append(r["seed"])
        elif (
            v == "fail"
            and not r["probe"]
            and kind == "diverged"
            and r["whys"] == ["ops"]
            and r["trigger"] == "State::propose_cc"
        ):
            # Testbed issue #81, as the removed gate whitelists it: a Storage-ops-only
            # difference at propose_cc, nothing to do with reads.
            issue81.append(r["seed"])
        else:
            other.append(r)
    if rc != 0:
        problems.append(f"cargo test exited {rc}; the test never fails on a walk, so this is a crash")
    if defect:
        problems.append(f"a stale read in walks that reused no context (a defect, not R-01): {defect}")
    if other:
        problems.append(f"{len(other)} walks failed outside the known classes: {other[:3]}")
    print(
        f"strict walks {len(rows)} of {walks}, exit {rc}: pass {len(rows) - len(hazard) - len(defect) - len(aborts) - len(issue81) - len(other)}, "
        f"R-01 hits (informational; a reused context in the walk) {len(hazard)} {hazard[:5]}, first at seed {min(hazard) if hazard else None}, "
        f"stale with no reused context (defect) {len(defect)}, known-bug aborts ({KNOWN_ABORT}) {len(aborts)}, issue #81 divergences {len(issue81)} {issue81[:5]}, other {len(other)}"
    )
    return problems


def ledger(log: str, rc: int, walks: int) -> list[str]:
    problems = []
    rows = lines(log, "READ-LEDGER")
    if rc != 0:
        problems.append(f"cargo test exited {rc}")
    if len(rows) != 1:
        problems.append(f"{len(rows)} ledger lines, expected 1")
        return problems
    d = rows[0]
    if walks < 1:
        problems.append(f"{walks} walks requested: the gate would pass on nothing")
    if d["requests"] < 1:
        problems.append("no read request was accepted in any walk")
    if d["walks"] != walks:
        problems.append(f"{d['walks']} walks judged, expected {walks}")
    if d["other_aborts"]:
        problems.append(f"driver aborts outside {KNOWN_ABORT}: {d['other_aborts']}")
    if d["refused"]:
        problems.append(f"the driver refused model steps in walks {d['refused']}")
    if d["defects"]:
        problems.append(f"a stale read in walks that reused no context (a defect, not R-01): {d['defects']}")
    if d["answered"] == 0:
        problems.append("no walk completed a read: the oracle was never exercised")
    print("READ-LEDGER " + json.dumps(d))
    return problems


DEFAULTS = {"n": "100", "ledger": "3000", "base": ""}


def settings(text: str) -> dict[str, str]:
    """The read part of the dispatch input widen_local: the token `read` and `n=N` (probed strict
    walks; the unprobed job runs ten times as many), `ledger=N`, `base=SHA`. Any other token (the
    lane 57 job names are separate dispatches), a repeated or empty value, a non-number, a
    malformed commit, a missing `read` and whitespace alone are errors."""
    if not text.strip():
        raise ValueError("the input holds no settings")
    out = dict(DEFAULTS)
    seen = set()
    tokens = text.split()
    if tokens.count("read") != 1:
        raise ValueError("the token `read` must appear once")
    for token in tokens:
        if token == "read":
            continue
        key, eq, value = token.partition("=")
        if not eq or key not in DEFAULTS or key in seen or not value:
            raise ValueError(f"unrecognized token {token!r}")
        if key == "base" and not re.fullmatch(r"[0-9a-f]{7,40}", value):
            raise ValueError(f"base={value!r} is no commit")
        if key != "base" and not (value.isascii() and value.isdigit() and int(value) >= 1):
            raise ValueError(f"{key}={value!r} is no positive number")
        seen.add(key)
        out[key] = value
    return out


def main() -> int:
    if sys.argv[1] == "settings":
        try:
            print(settings(sys.argv[2])[sys.argv[3]])
        except (ValueError, KeyError) as e:
            print(f"::error::{e}")
            return 1
        return 0
    mode, log, rc = sys.argv[1], sys.argv[2], int(sys.argv[3])
    if mode == "controls":
        problems = controls(log, rc)
    elif mode == "strict":
        problems = strict(log, rc, int(sys.argv[4]))
    elif mode == "ledger":
        problems = ledger(log, rc, int(sys.argv[4]))
    else:
        problems = [f"unknown mode {mode}"]
    for p in problems:
        print(f"::error::{p}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
