"""Require an exact Ready assertion failure for each equal-term mutant."""
import json
import os
from pathlib import Path
import shutil
import subprocess

from controls import OUT


def run(variant, line, checks):
    directory = Path("target/history-evidence") / variant
    directory.mkdir(parents=True, exist_ok=True)
    spec = directory / "ready_wide.spock"
    shutil.copyfile(OUT / spec.name, spec)
    source = (OUT / "reads.spock").read_bytes()
    assert source == Path("eval/raftrs/history/reads.spock").read_bytes()
    if line:
        lines = source.splitlines(keepends=True)
        old = b".term < self.#newest"
        assert lines[line - 1].count(old) == 1
        lines[line - 1] = lines[line - 1].replace(old, b".term <= self.#newest")
        source = b"".join(lines)
    (directory / "reads.spock").write_bytes(source)
    for name, step in checks:
        trace = directory / f"{name}.ready.jsonl"
        shutil.copyfile(OUT / trace.name, trace)
        by_input = {}
        offset = 0
        for i, row in enumerate(map(json.loads, trace.read_text().splitlines()), 1):
            if row["action"] == "State::start" and row["args"][0] == "n1":
                offset += 1
            if row["action"] == "State::inspect" and row["args"] == ["n1", 7]:
                assert offset not in by_input
                by_input[offset] = i
        assert list(by_input) == ([10, 13] if name == "control_r01_green" else [10])
        result = subprocess.run(
            [os.environ["SPOCK_BIN"], "trace", "check", "--json", "--model",
             "ready_confirm", spec, trace], capture_output=True,
        )
        (directory / f"{name}.json").write_bytes(result.stdout)
        (directory / f"{name}.stderr").write_bytes(result.stderr)
        (directory / f"{name}.metadata.json").write_text(json.dumps(
            {"exit": result.returncode, "input_to_trace_line": by_input, "mutated_line": line}
        ) + "\n")
        outcome = json.loads(result.stdout)["outcome"]
        print(variant, name, by_input, result.returncode, outcome, flush=True)
        if line:
            assert result.returncode == 12 and outcome["kind"] == "invariant"
            assert outcome["name"] == "State::confirmed" and outcome["line"] == by_input[step]
        else:
            assert result.returncode == 0 and outcome["kind"] == "matches"


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("mutation checks require assertions")
    green = "control_r01_green"
    run("freeze", None, [(green, None), ("unique", None)])
    run("stale_pending", 67, [(green, 10), ("unique", 10)])
    run("stale_reuse", 71, [(green, 13)])
