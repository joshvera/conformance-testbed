#!/usr/bin/env python3
"""Tests of ci/read_fresh_gate.py on fabricated logs: the gate must fail on a defect, on a short
or empty run and on a crash, and the dispatch input must reject what it does not know."""

import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import read_fresh_gate as gate  # noqa: E402


def ledger_line(**over):
    d = {"walks": 5, "first_violating_walk": None, "violating": [], "unique_ctx_stale": [], "defects": [],
         "requests": 9, "answered": 4, "answered_floor_above_1": 0, "walks_with_reused_ctx": 1,
         "known_bug_aborts": [], "other_aborts": [], "refused": []}
    d.update(over)
    return "READ-LEDGER " + json.dumps(d)


def walk_line(seed, **over):
    d = {"seed": seed, "verdict": "pass", "reused": False}
    d.update(over)
    return "READ-WALK " + json.dumps(d)


def main_exit(*argv):
    out = io.StringIO()
    old = sys.argv
    sys.argv = ["read_fresh_gate.py", *argv]
    try:
        with contextlib.redirect_stdout(out):
            return gate.main(), out.getvalue()
    finally:
        sys.argv = old


def on(text, *argv):
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / "log"
        path.write_text(text)
        return main_exit(argv[0], str(path), *argv[1:])


class Ledger(unittest.TestCase):
    def test_clean(self):
        self.assertEqual(on(ledger_line(), "ledger", "0", "5")[0], 0)

    def test_defect_fails(self):
        code, out = on(ledger_line(defects=[3], unique_ctx_stale=[3], violating=[3]), "ledger", "0", "5")
        self.assertEqual(code, 1)
        self.assertIn("defect", out)

    def test_hazard_hits_alone_pass(self):
        self.assertEqual(on(ledger_line(violating=[1], first_violating_walk=2), "ledger", "0", "5")[0], 0)

    def test_short_missing_and_crashed_runs_fail(self):
        self.assertEqual(on(ledger_line(walks=4), "ledger", "0", "5")[0], 1)
        self.assertEqual(on("", "ledger", "0", "5")[0], 1)
        self.assertEqual(on(ledger_line(), "ledger", "101", "5")[0], 1)
        self.assertEqual(on(ledger_line(requests=0), "ledger", "0", "5")[0], 1)
        self.assertEqual(on(ledger_line(other_aborts=[[2, "x.rs:1"]]), "ledger", "0", "5")[0], 1)


class Strict(unittest.TestCase):
    def log(self, rows, summary=None):
        s = {"walks": len(rows), "errors": 0, "requests": 3}
        s.update(summary or {})
        return "\n".join(rows + ["READ-SUMMARY " + json.dumps(s)])

    def test_clean_and_hazard_pass(self):
        rows = [walk_line(0), walk_line(1, verdict="fail", probe=True, reused=True, whys=[],
                                        kind={"violated": "State::read_commit"}, trigger="State::deliver")]
        self.assertEqual(on(self.log(rows), "strict", "0", "2")[0], 0)

    def test_a_stale_read_with_no_reuse_fails(self):
        rows = [walk_line(0, verdict="fail", probe=False, reused=False, whys=[],
                          kind={"violated": "State::read_commit_unique"}, trigger="State::deliver")]
        self.assertEqual(on(self.log(rows), "strict", "0", "1")[0], 1)

    def test_empty_short_and_idle_runs_fail(self):
        self.assertEqual(on("", "strict", "0", "1")[0], 1)
        self.assertEqual(on(self.log([walk_line(0)]), "strict", "0", "2")[0], 1)
        self.assertEqual(on(self.log([]), "strict", "0", "0")[0], 1)
        self.assertEqual(on(self.log([walk_line(0)], {"requests": 0}), "strict", "0", "1")[0], 1)
        self.assertEqual(on(self.log([walk_line(0)]), "strict", "1", "1")[0], 1)


class Settings(unittest.TestCase):
    def test_accepted(self):
        self.assertEqual(gate.settings("read n=7 ledger=9 base=abcdef1")["ledger"], "9")
        self.assertEqual(gate.settings("read")["ledger"], "3000")
        self.assertEqual(gate.settings("n=5 read")["n"], "5")

    def test_rejected(self):
        for bad in ["   ", "go", "n=7", "read read", "read extra=1", "read n=", "read n=1 n=2", "read n=*",
                    "read n=0", "read n=-1", "read n=1x", "read base=HEAD", "read base=abc", "read *",
                    "read walks=7", "read controls", "read parity", "read ../x"]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                gate.settings(bad)
        self.assertEqual(main_exit("settings", "read n=7 bogus", "n")[0], 1)


if __name__ == "__main__":
    unittest.main()
