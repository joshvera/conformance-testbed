"""Check observed R-01 prefixes. Spock owns the ticket book and the floor calculation."""
import json
import os
from pathlib import Path
import subprocess
import sys

OUT = Path("target/history")
KEYS = ("n1", "n2", "n3")


def replay(spec, model, rows, evidence=None):
    data = "".join(json.dumps(r) + "\n" for r in rows)
    run = subprocess.run(
        [os.environ["SPOCK_BIN"], "trace", "check", "--json", "--model", model,
         OUT / f"{spec}.spock", "-"],
        input=data, text=True, stdout=subprocess.PIPE,
    )
    if evidence:
        evidence.with_suffix(".jsonl").write_text(data)
        evidence.with_suffix(".json").write_text(run.stdout)
    outcome = json.loads(run.stdout)["outcome"]
    return run.returncode, outcome


def check(spec, model, rows, failure=None):
    code, outcome = replay(spec, model, rows)
    if failure is None:
        assert (code, outcome["kind"]) == (0, "matches"), str(outcome)[:1000]
    else:
        name, line = failure
        actual = code, outcome["kind"], outcome.get("name"), outcome.get("line")
        assert actual == (12, "invariant", "State::" + name, line), (actual, failure, str(outcome)[:500])


def event(action, *args, **state):
    return {"action": "State::" + action if action else None, "args": args, "state": state}


def byte(value, limit=255):
    if type(value) is not int or not 0 <= value <= limit:
        raise ValueError(f"invalid observation {value!r}, expected 0..{limit}")
    return value


def observations(rows, limit, floors=None, stages=(), fresh_at=()):
    # One start per node per input, even on a quiet step or a dropped packet.
    log = [event(None, events=0, answers=0)]
    answers = []
    count = 0
    for step, (prev, row) in enumerate(zip(rows, rows[1:]), 1):
        before, after = (dict(r["state"]["node"]) for r in (prev, row))
        assert set(before) == set(after) == set(KEYS)
        newest = max((a["term"] for a in after.values() if a["role"] == "Leader"), default=0)
        for n in KEYS:
            log.append(event("start", n, byte(newest)))
        for n in KEYS:
            b, a = before[n], after[n]
            restart = row["action"] in ("State::restart", "State::crash") and row["args"][0] == n
            if restart or b["term"] != a["term"] or (b["role"] == "Leader" and a["role"] != "Leader"):
                log.append(event("clear", n))
            if row["action"] == "State::read" and row["args"][0] == n:
                def held(r):
                    return sum(len(r[k]) for k in ("read_queue", "postponed", "reads"))

                accepted = a["role"] == "Leader" and held(a) == held(b) + 1
            else:
                accepted = False
            if accepted:
                ctx = byte(row["args"][1])
                log.extend(event("commit", byte(r["commit"], limit)) for r in before.values())
                log.extend([event("serve", byte(b["term"])), event("offset", byte(len(b["reads"])))])
                count += 1
                log.append(event("ask", n, ctx, events=count))
                if floors is not None:
                    log.append(event("inspect", n, 1))
                if floors is not None and newest > b["term"]:
                    log.append(event("inspect", n, 2))
                    if count == 4 and ctx == 1:
                        log.append(event("inspect", n, 3))
            start = 0 if restart else b["handed"]
            assert 0 <= start <= a["handed"] <= len(a["reads"])
            for j in range(start, a["handed"]):
                answer = a["reads"][j]
                ctx, index = byte(answer["ctx"]), byte(answer["index"], limit)
                log.extend([event("offset", byte(j)), event("returned", index)])
                floor = None
                if floors is not None:
                    floor = byte(floors[len(answers)], limit)
                    log.append(event("expect_floor", floor))
                count += 1
                log.append(event("give", n, ctx, answers=len(answers) + 1, events=count))
                answers.append((step, n, count, ctx, floor, index, len(log)))
                if floors is not None and len(answers) == 1:
                    log.append(event("inspect", n, 5))
        if step in fresh_at:
            # Check the input boundary, after every handout. An empty book must fail.
            assert row["action"] == "State::read" and row["args"] == ["n1", 1]
            log.append(event("inspect", "n1", 7))
        for stage, hit in enumerate(stages, 1):
            if hit["input_index"] == step:
                log.append(event("inspect", hit["key"], stage))
    return log, answers


def control(name, steps, floors, unique=False):
    rows = [json.loads(line) for line in (OUT / f"{name}.jsonl").read_text().splitlines()]
    assert len(rows) == steps + 1
    spec = "ready" if name in ("aimed", "completed") else "ready_wide"
    red = len(floors) == 3
    if unique:
        original = [json.loads(line) for line in (OUT / "control_r01.jsonl").read_text().splitlines()]
        for i, (a, b) in enumerate(zip(original, rows)):
            assert a["action"] == b["action"]
            if i == 29:
                assert a["args"] == ["n1", 1] and b["args"] == ["n1", 3]
            else:
                assert a["args"] == b["args"]
        assert [q["ctx"] for q in dict(rows[-1]["state"]["node"])["n1"]["read_queue"]] == [2, 3]
        check("raftrs", "fresh_control", rows)
    else:
        check("raftrs", "hist_restart", rows)
        check("raftrs", "history_sentinel", rows, ("no_final", steps + 1) if red else None)

    fresh_at = {"control_r01_green": (10, 13), "unique": (10,)}.get(name, ())
    log, answers = observations(rows, 3 if spec == "ready" else 255, floors, fresh_at=fresh_at)
    assert len(answers) == len(floors) and answers[0][1:6] == ("n1", 2, 1, 1, 1)
    if red:
        assert [a[:6] for a in answers[1:]] == [
            (steps, "n1", 5, 2, floors[1], 1), (steps, "n1", 6, 1, floors[2], 1)]
    elif not unique:
        assert answers[1][1:6] == ("n1", 4, 1, 1, 1)
    if red or unique:
        echo = rows[-1]["args"][0]
        assert rows[-1]["action"] == "State::deliver"
        assert (echo["kind"], echo["ctx"], echo["to"]) == ("MsgHeartbeatResponse", 1, "n1")
    log.append(event("inspect", "n1", 4 if red else 6 if unique else 5))
    (OUT / f"{name}.ready.jsonl").write_text("".join(json.dumps(e) + "\n" for e in log))
    first = ("read_commit", answers[1][-1]) if red else None
    check(spec, "ready_oracle", log, first)
    check(spec, "ready_confirm", log)
    if name == "control_r01":
        # Remove only the last give. Y still violates and the final keyed probe must now fail.
        probes = [{"input_index": i, "key": "n1"} for i in (10, 28, 29, 30)]
        recorded, batch = observations(rows, 255, stages=probes)
        check(spec, "ready_confirm", recorded)
        check(spec, "ready_oracle", recorded, ("read_commit", batch[1][-1]))
        probes[-1]["key"] = "n2"
        wrong_key, _ = observations(rows, 255, stages=probes)
        check(spec, "ready_confirm", wrong_key, ("confirmed", len(wrong_key)))
        print("recorded offsets 10/28/29/30 confirmed on n1, rejected on wrong final key")
        shortened = log.copy()
        del shortened[answers[-1][-1] - 1]
        check(spec, "ready_oracle", shortened, first)
        check(spec, "ready_confirm", shortened, ("confirmed", len(shortened)))
        print("omitted X: read_commit at Y, batch rejected")
    print(name, steps, "inputs, confirmed", [a[:6] for a in answers], "first violation", 5 if red else None)


def cases(directory):
    unique = "RAFTRS_UNIQUE_CTX" in os.environ
    output = OUT / ("unique" if unique else "cases")
    ladder = ["pending", "stale_pending", "stale_reuse", "stale_reuse_answered"]
    for path in sorted(directory.glob("*.json")):
        if path.name == "goals.json":
            continue
        case = json.loads(path.read_text())
        capture = output / (path.stem + ".jsonl")
        rows = [json.loads(line) for line in capture.read_text().splitlines()]
        assert len(rows) == len(case["inputs"]) + 1
        next_id = 1
        for row, original in zip(rows[1:], case["inputs"], strict=True):
            assert row["action"] == original["action"] and original["expect"] == "taken"
            expected = original["args"].copy()
            if unique and row["action"] == "State::read":
                expected[1] = byte(next_id)
                next_id += 1
            assert row["args"] == expected
        hits = case["stages"]
        if case["model"] == "flat_final":
            ladder = ["stale_reuse_answered"]
        assert 1 <= len(hits) <= len(ladder)
        for name, hit in zip(ladder, hits):
            assert hit["goal"] == "reads::Reads::" + name
            assert hit["key"] in KEYS and 0 < hit["input_index"] < len(rows)
        assert hits[-1]["input_index"] == len(rows) - 1
        def archive(label):
            return output / (path.stem + "-" + label)
        if not unique:
            status, prefix = replay("raftrs", case["model"], rows, archive("prefix"))
            assert status == 0 and prefix["kind"] == "matches", str(prefix)[:500]
        # An oracle violation can stop early. Always check every handout separately.
        log, answers = observations(rows, 255)
        code, first = replay("ready_wide", "ready_oracle", log, archive("oracle"))
        status, result = replay("ready_wide", "ready_confirm", log, archive("batch"))
        assert status == 0 and result["kind"] == "matches", str(result)[:500]
        for i, hit in enumerate(hits, 1):
            stage = 4 if case["model"] == "flat_final" else i
            probe, _ = observations(rows[:hit["input_index"] + 1], 255)
            probe.append(event("inspect", hit["key"], stage))
            status, result = replay("ready_wide", "ready_confirm", probe, archive(f"stage-{stage}"))
            reached = status == 0 and result["kind"] == "matches"
            if not reached:
                assert unique and status == 12 and result["kind"] == "invariant"
                assert result["line"] == len(probe) and result["name"] == "State::confirmed"
            print(path.name, hit, "confirmed", reached)
        if code == 12 and first.get("name") == "State::read_commit":
            assert first["kind"] == "invariant" and first["line"] in [a[-1] for a in answers]
            print(path.name, "read_commit", first["line"])
        else:
            assert code == 0 and first["kind"] == "matches", str(first)[:500]
            print(path.name, "oracle_clean" if unique else "reached_clean")


def boundaries(spec, limit):
    # Neither negative stale predicate is enough to establish a pending request.
    check(spec, "ready_confirm", [event(None), event("inspect", "n1", 7)], ("confirmed", 2))
    # Reset must remove both a pending ticket and the leadership's reuse history.
    log = [event(None), event("start", "n1", 1), event("serve", 1),
           event("ask", "n1", 3), event("clear", "n1"), event("inspect", "n1", 5),
           event("start", "n1", 2), event("ask", "n1", 3), event("inspect", "n1", 6),
           event("clear", "n1"), event("start", "n1", 1)]
    for i, ctx in enumerate([0, 3, 255]):
        log.extend([event("commit", limit), event("offset", i), event("ask", "n1", ctx),
                    event("returned", limit), event("expect_floor", limit),
                    event("give", "n1", ctx), event("inspect", "n1", 5)])
    check(spec, "ready_oracle", log)
    check(spec, "ready_confirm", log)
    for x in [-1, limit + 1]:
        try:
            byte(x, limit)
        except ValueError:
            continue
        raise AssertionError(f"accepted {x} outside 0..{limit}")
    print(spec, "reset, contexts 0/3/255 and upper bound", limit, "confirmed")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("history controls require assertions")
    if len(sys.argv) == 2:
        cases(Path(sys.argv[1]))
        sys.exit(0)
    boundaries("ready", 3)
    boundaries("ready_wide", 255)
    control("aimed", 30, [1, 3, 3])
    control("completed", 15, [1, 1])
    control("control_r01", 30, [1, 3, 3])
    control("control_r01_green", 15, [1, 1])
    control("control_r01_high", 42, [1, 6, 6])
    control("unique", 30, [1], unique=True)
