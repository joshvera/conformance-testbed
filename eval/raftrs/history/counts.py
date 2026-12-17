"""Count only end-to-end observations of completed historical driver runs."""
from collections import Counter
import json
from pathlib import Path
import sys

from controls import byte, event, replay


def test_stage(log, node, stage):
    code, result = replay("ready_wide", "ready_confirm", log + [event("inspect", node, stage)])
    if code == 0 and result["kind"] == "matches":
        return True
    assert code == 12 and result["name"] == "State::confirmed" and result["line"] == len(log) + 1, result
    return False


def measure(events):
    log = [event(None)]
    answers = []
    stats = Counter()
    for row in events:
        if "clear" in row:
            log.extend([event("start", row["clear"], 0), event("clear", row["clear"])])
            continue
        n, newest, term = row["node"], byte(row["newest"]), byte(row["term"])
        log.append(event("start", n, newest))
        if row["ctx"] is not None:
            log.extend(event("commit", byte(x)) for x in row["commits"])
            log.extend([event("serve", term), event("offset", byte(row["seen"])),
                        event("ask", n, byte(row["ctx"]))])
            stats["reads"] += 1
            if term < newest:
                log.append(event("inspect", n, 2))
                stats["stale_reads"] += 1
                stats["stale_reuse"] += test_stage(log, n, 3)
            else:
                log.append(event("inspect", n, 7))
        for j, answer in enumerate(row["answers"], row["start"]):
            log.extend([event("offset", byte(j)), event("returned", byte(answer["index"])),
                        event("give", n, byte(answer["ctx"]))])
            answers.append(len(log))
            if term < newest:
                stats["stale_answers"] += 1
        if row["answers"] and term < newest:
            stats["stale_reuse_answered_batches"] += test_stage(log, n, 4)
    if stats["reads"] or answers:
        code, batch = replay("ready_wide", "ready_confirm", log)
        if code == 12 and batch["name"] == "State::confirmed" and batch["line"] in answers:
            return Counter(unmatched_runs=1)
        assert code == 0 and batch["kind"] == "matches", batch
        stats["answered"] = len(answers)
        code, first = replay("ready_wide", "ready_oracle", log)
        if code == 12:
            assert first["name"] == "State::read_commit" and first["line"] in answers
            stats["read_commit"] += 1
        else:
            assert code == 0 and first["kind"] == "matches", first
    stats["confirmed_runs"] += 1
    return stats


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("history counts require assertions")
    total = Counter()
    for line in Path(sys.argv[1]).read_text().splitlines():
        if line.startswith("HISTORY-SAMPLE "):
            sample = json.loads(line.split(" ", 1)[1])
            total["runs"] += 1
            if not sample["complete"]:
                total["incomplete"] += 1
                continue
            total.update(measure(sample["events"]))
    assert total["runs"] > 0
    print(json.dumps(total, sort_keys=True))
