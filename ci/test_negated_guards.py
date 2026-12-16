#!/usr/bin/env python3
"""Tests of ci/negated_guards.py on synthetic summaries: a correct hit, a miss, invalid runs."""

import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).parent))
import negated_guards as ng  # noqa: E402

CAMPAIGN = "State::campaign"


def summary(challenge, row, cases=1, hits=None, **over):
    s = {
        "run": {"family": "negated_guard", "challenge": challenge == "1",
                "probes": {f"{CAMPAIGN} {'taken' if challenge == '1' else 'refused'}": cases}},
        "verdicts": dict(row), "by_action": {CAMPAIGN: row}, "cases_by_action": {CAMPAIGN: cases},
        "campaigns_started": {}, "hits": hits or {}, "monitor_errors": 0, "walk_errors": 0,
        "masked_campaigns": 0, "runs": cases, "stopped": {},
        "stats": {"unpromotable_removed": 0, "unpromotable_learner": 0},
    }
    s.update(over)
    return s


def run(function, **kw):
    """The exit code (0 for none) and output of a check."""
    out = io.StringIO()
    try:
        with contextlib.redirect_stdout(out):
            function(type("Args", (), kw))
    except SystemExit as e:
        return e.code, out.getvalue()
    return 0, out.getvalue()


def log(directory, *summaries):
    path = pathlib.Path(directory) / "replay.log"
    path.write_text("".join("BLIND-SUMMARY " + json.dumps(s) + "\n" for s in summaries))
    return str(path)


class Replay(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)

    def check(self, s, challenge):
        return run(ng.replay, log=log(self.dir.name, s), challenge=challenge, action=CAMPAIGN)[0]

    def test_a_correct_hit_passes_though_one_case_earns_two_verdicts(self):
        row = {"conformance_finding": 1, "oracle_finding": 1}
        hit = summary("1", row, hits={ng.R07: 1})
        self.assertEqual(self.check(hit, "1"), 0)

    def test_a_valid_miss_fails_with_its_own_code(self):
        miss = summary("1", {"conformance_finding": 1}, hits={})
        self.assertEqual(self.check(miss, "1"), 3)

    def test_invalid_runs_fail(self):
        row = {"conformance_finding": 1, "oracle_finding": 1}
        hits = {ng.R07: 1}
        for bad in (
            summary("1", {"invalid_experiment": 1}, hits=hits),
            summary("1", {"prefix_failure": 1}, hits=hits),
            summary("1", row, hits=hits, monitor_errors=1),
            summary("1", row, hits=hits, masked_campaigns=1),
            summary("1", row, hits=hits, cases_by_action={}),
        ):
            self.assertEqual(self.check(bad, "1"), 1, bad)
        self.assertEqual(run(ng.replay, log=log(self.dir.name), challenge="1", action=CAMPAIGN)[0], 1)

    def test_the_challenge_off_control_must_be_all_clean(self):
        self.assertEqual(self.check(summary("0", {"clean": 1}), "0"), 0)
        self.assertEqual(self.check(summary("0", {"conformance_finding": 1}), "0"), 1)


class Baseline(unittest.TestCase):
    def run_baseline(self, s, outcome="ok", rc=0):
        with tempfile.TemporaryDirectory() as d:
            check = pathlib.Path(d) / "check.json"
            check.write_text(json.dumps({"outcome": {"kind": outcome}}))
            s["run"]["family"] = "guard"
            return run(ng.baseline, log=log(d, s), family="guards", check=str(check), rc=rc)

    def test_a_finished_search_and_clean_replay_is_a_valid_miss(self):
        code, out = self.run_baseline(summary("1", {}))
        self.assertEqual(code, 0)
        self.assertIn('"valid": true', out)

    def test_nothing_that_went_wrong_is_a_miss(self):
        self.assertEqual(self.run_baseline(summary("1", {}), rc=20)[0], 1)
        self.assertEqual(self.run_baseline(summary("1", {}), outcome="error")[0], 1)
        self.assertEqual(self.run_baseline(summary("1", {}, stopped={"refused": 2}))[0], 1)
        self.assertEqual(self.run_baseline(summary("1", {}, monitor_errors=1))[0], 1)
        self.assertEqual(self.run_baseline(summary("1", {}, runs=0))[0], 1)


class SameSearch(unittest.TestCase):
    def same(self, a, b):
        with tempfile.TemporaryDirectory() as d:
            paths = []
            for n, r in enumerate((a, b)):
                p = pathlib.Path(d) / f"{n}.json"
                p.write_text(json.dumps(r))
                paths.append(str(p))
            return run(ng.same_search, a=paths[0], b=paths[1])[0]

    def test_equal_counts_pass_and_missing_or_different_ones_fail(self):
        self.assertEqual(self.same({"distinct": 5, "depth": 2}, {"distinct": 5, "depth": 2}), 0)
        self.assertEqual(self.same({"distinct": 5, "depth": 2}, {"distinct": 6, "depth": 2}), 1)
        self.assertEqual(self.same({}, {}), 1)
        self.assertEqual(self.same({"distinct": 5, "depth": None}, {"distinct": 5, "depth": None}), 1)


if __name__ == "__main__":
    unittest.main()
