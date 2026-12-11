"""The numbers of eval/redb/README.md's Results, computed from the committed campaign outputs.

    python3 -m unittest eval/redb/test_runs.py

Each test reads one output in runs/ (see runs/MANIFEST.txt for what produced it) and asserts the
README's figures for it, so the README cannot drift from the data. check_faults.py replays one
walk per fault against redb and Spock; this file checks the whole campaigns' tallies."""
import collections
import json
import pathlib
import re
import unittest

RUNS = pathlib.Path(__file__).resolve().parent / "runs" / "2026-12-09"
FAULTS = 22


def load(name):
    with open(RUNS / name) as f:
        return json.load(f)


def summary(name):
    return load(name)["summary"]


def tally(walks, key):
    return collections.Counter(key(w) for w in walks)


def action(w):
    """The action of the line a divergence starts from (`null`: the initial open)."""
    return re.search(r'"action":(null|"[^"]*")', w["detail"]).group(1).strip('"')


class Clean(unittest.TestCase):
    def test_default_cache(self):
        s = summary("clean.json")
        self.assertEqual((s["walks"], s["lines"], s["ops"], s["power_losses"]), (4800, 288000, 1183663, 14067))
        self.assertEqual((s["model"], s["rejected"], s["broken"]), ("walk", [], []))

    def test_small_cache(self):
        s = summary("clean-cache16k.json")
        self.assertEqual((s["walks"], s["lines"], s["ops"], s["power_losses"]), (4800, 288000, 1470718, 18557))
        self.assertEqual((s["cache"], s["rejected"], s["broken"]), (16384, [], []))

    def test_reads_add_one_op_per_line(self):
        # 288,000 Disk.reads ops over the 895,663 of the model without reads: +32%.
        self.assertEqual(round(100 * 288000 / 895663), 32)


class Strict(unittest.TestCase):
    def test_strict_handler_rejects(self):
        s = summary("strict.json")
        self.assertEqual((s["walks"], s["model"]), (400, "strict"))
        self.assertEqual(tally(s["rejected"], lambda w: w["verdict"]), {"state": 221, "ops": 21})


class Faults(unittest.TestCase):
    def check(self, name, cache, caught, rates):
        s = summary(name)
        self.assertEqual((s["faults"], s["cache"]), (FAULTS, cache))
        self.assertEqual((s["caught"], s["by_trace"]), (caught, caught))
        by = s["by_fault"]
        for fault, n in rates.items():
            self.assertEqual(by[fault]["walks_failed"], n, fault)
        return by

    def test_default_cache(self):
        by = self.check("faults.json", None, 21, {
            "sync_noop": 92, "sync_header_only": 92, "trim_ignored": 86, "sync_data_only": 74,
            "sync_drops_last": 71, "read_stale": 0})
        self.assertEqual([f for f, v in by.items() if not v["caught"]], ["read_stale"])
        self.assertEqual(by["read_stale"]["walks"], 100)
        for fault, reads in {"write_lost": 47, "page_misdirect": 49, "len_lies": 31}.items():
            self.assertEqual(by[fault]["how"].get("reads"), reads, fault)

    def test_small_cache(self):
        by = self.check("faults-cache16k.json", 16384, 22, {
            "sync_noop": 97, "sync_header_only": 97, "trim_ignored": 83, "sync_data_only": 84,
            "sync_drops_last": 82, "read_stale": 100})
        self.assertEqual(by["read_stale"]["how"]["reads"], 92)
        # redb panics on the misdirected page and aborts: 33 of 100 walks are lost.
        self.assertEqual((by["page_misdirect"]["walks"], by["page_misdirect"]["walks_failed"]), (67, 67))
        self.assertEqual(summary("faults-cache16k.json")["broken"], ["page_misdirect"])

    def test_every_fault_is_in_both_runs(self):
        self.assertEqual(set(summary("faults.json")["by_fault"]), set(summary("faults-cache16k.json")["by_fault"]))


class Redb41(unittest.TestCase):
    def test_ops_checked(self):
        s = summary("v4-check.json")
        self.assertEqual(s["walks"], 400)
        rejected = s["rejected"]
        self.assertEqual(len(rejected), 400)
        diverged = [w for w in rejected if w["verdict"] != "refused"]
        self.assertEqual(tally(diverged, action), {"null": 253, "State::abort": 74, "State::commit": 61})
        refused = [w for w in rejected if w["verdict"] == "refused"]
        self.assertEqual(len(refused), 12)
        self.assertTrue(all("check_integrity found the database corrupt" in w["detail"] for w in refused))

    def test_state_only(self):
        s = summary("v4-check-state.json")
        self.assertEqual((s["walks"], len(s["rejected"])), (400, 201))

        def why(w):
            d = w["detail"]
            if w["verdict"] != "refused":
                return w["verdict"]
            if "panic" in d:
                return "panic"
            if "found the database corrupt" in d:
                return "corrupt"
            if "Primary is corrupted despite" in d:
                return "primary"
            return "other"
        self.assertEqual(tally(s["rejected"], why), {"corrupt": 116, "primary": 68, "panic": 4, "state": 13})
        self.assertTrue(all("State::check" in w["detail"] for w in s["rejected"] if w["verdict"] == "refused"))

    def test_grow_crash(self):
        s = summary("v4-grow.json")
        self.assertEqual((s["walks"], s["partial"]["chunks"], s["partial"]["of"]), (650, 65, 100))
        self.assertEqual(len(s["rejected"]), 20)
        for w in s["rejected"]:
            self.assertEqual(w["verdict"], "refused")
            self.assertIn("State::reopen", w["detail"])
            self.assertIn("raw_file_len", w["detail"])
        walks = [w for r in load("v4-grow.json")["runs"] for w in r["walks"]]
        self.assertFalse([w for w in walks if w["verdict"] not in ("pass", "refused")])


if __name__ == "__main__":
    unittest.main()
