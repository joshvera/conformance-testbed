"""Check observed R-01 prefixes. Spock owns the ticket book and the floor calculation."""
import json
import os
from pathlib import Path
import subprocess

OUT = Path("target/history")
KEYS = ("n1", "n2", "n3")


def check(spec, model, rows, failure=None):
    data = "".join(json.dumps(r) + "\n" for r in rows)
    run = subprocess.run(
        [os.environ["SPOCK_BIN"], "trace", "check", "--json", "--model", model,
         OUT / f"{spec}.spock", "-"],
        input=data, text=True, stdout=subprocess.PIPE,
    )
    outcome = json.loads(run.stdout)["outcome"]
    if failure is None:
        assert (run.returncode, outcome["kind"]) == (0, "matches"), str(outcome)[:1000]
    else:
        name, line = failure
        actual = run.returncode, outcome["kind"], outcome.get("name"), outcome.get("line")
        assert actual == (12, "invariant", "State::" + name, line), (actual, failure, str(outcome)[:500])


def event(action, *args, **state):
    return {"action": "State::" + action if action else None, "args": args, "state": state}


def byte(value, limit=255):
    if type(value) is not int or not 0 <= value <= limit:
        raise ValueError(f"invalid observation {value!r}, expected 0..{limit}")
    return value


def observations(rows, limit, floors):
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

                assert a["role"] == "Leader" and held(a) == held(b) + 1
                ctx = byte(row["args"][1])
                log.extend(event("commit", byte(r["commit"], limit)) for r in before.values())
                log.extend([event("serve", byte(b["term"])), event("offset", byte(len(b["reads"])))])
                count += 1
                log.append(event("ask", n, ctx, events=count))
                log.append(event("inspect", n, 1))
                if newest > b["term"]:
                    log.append(event("inspect", n, 2))
                    if count == 4 and ctx == 1:
                        log.append(event("inspect", n, 3))
            start = 0 if restart else b["handed"]
            assert 0 <= start <= a["handed"] <= len(a["reads"])
            for j in range(start, a["handed"]):
                answer = a["reads"][j]
                ctx, index = byte(answer["ctx"]), byte(answer["index"], limit)
                floor = byte(floors[len(answers)], limit)
                log.extend([event("offset", byte(j)), event("returned", index), event("expect_floor", floor)])
                count += 1
                log.append(event("give", n, ctx, answers=len(answers) + 1, events=count))
                answers.append((step, n, count, ctx, floor, index, len(log)))
                if len(answers) == 1:
                    log.append(event("inspect", n, 5))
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

    log, answers = observations(rows, 3 if spec == "ready" else 255, floors)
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
        shortened = log.copy()
        del shortened[answers[-1][-1] - 1]
        check(spec, "ready_oracle", shortened, first)
        check(spec, "ready_confirm", shortened, ("confirmed", len(shortened)))
        print("omitted X: read_commit at Y, batch rejected")
    print(name, steps, "inputs, confirmed", [a[:6] for a in answers], "first violation", 5 if red else None)


def boundaries(spec, limit):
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
    boundaries("ready", 3)
    boundaries("ready_wide", 255)
    control("aimed", 30, [1, 3, 3])
    control("completed", 15, [1, 1])
    control("control_r01", 30, [1, 3, 3])
    control("control_r01_green", 15, [1, 1])
    control("control_r01_high", 42, [1, 6, 6])
    control("unique", 30, [1], unique=True)
