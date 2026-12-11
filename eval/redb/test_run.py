"""run.py's exit status: a missed fault, a false rejection or a panic fails the run."""
import importlib.util
import types
from pathlib import Path

spec = importlib.util.spec_from_file_location("redb_run", Path(__file__).with_name("run.py"))
run = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run)


def args(**k):
    return types.SimpleNamespace(**{"mode": "faults", "model": "walk", "expect_missed": "", **k})


FAULTS = {"broken": [], "by_fault": {"write_lost": {"caught": True}, "read_stale": {"caught": False}}}


def test_unexpected_miss_fails():
    assert run.problems_of(args(), FAULTS) == ["read_stale: no walk caught it"]


def test_expected_miss_passes():
    assert run.problems_of(args(expect_missed="read_stale"), FAULTS) == []


def test_expected_list_only_shrinks():
    out = run.problems_of(args(expect_missed="write_lost,read_stale,gone"), FAULTS)
    assert out == ["write_lost: caught, drop it from --expect-missed", "gone: in --expect-missed but not run"]


def test_false_rejection_and_panic_fail_clean():
    out = run.problems_of(args(mode="clean"), {"broken": ["seed 0"], "rejected": [{}, {}]})
    assert len(out) == 2


def test_strict_rejections_are_expected():
    assert run.problems_of(args(mode="clean", model="strict"), {"broken": [], "rejected": [{}]}) == []
