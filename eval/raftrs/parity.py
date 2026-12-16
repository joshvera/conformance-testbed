#!/usr/bin/env python3
"""Parity between the pre-migration raftrs model on its pinned Spock and the migrated model on
current Spock (.github/workflows/findings.yml, jobs parity-*).

  parity.py search FILE      one `spock check --json` report as one normalized JSON line
  parity.py controls FILE    a driver test log as its normalized observation lines
  parity.py compare OLD NEW  the two result directories side by side; exit 1 on any difference
"""
import json
import pathlib
import re
import sys


def search(path):
    try:
        r = json.load(open(path))
    except Exception as e:  # not JSON: keep what the tool printed
        return {"unparsed": str(e)}
    out = r.get("outcome", {}) if isinstance(r.get("outcome"), dict) else {}
    trace = r.get("trace") or []
    return {
        "outcome": out.get("kind"),
        "name": out.get("name") or out.get("cause") or out.get("invariant"),
        "distinct": r.get("distinct"),
        "depth": r.get("depth"),
        "actions": [s.get("action") for s in trace if isinstance(s, dict)],
    }


KEEP = (
    re.compile(r"^test \S+ \.\.\. (ok|FAILED|ignored)"),
    re.compile(r"^detected panic at step \d+: "),
    re.compile(r"^\S+ strict \d+ steps: "),
    re.compile(r"^walk \d+: \d+ steps  \S+"),
    re.compile(r"^(control \S+|green control|high control): "),
    re.compile(r"^terminal step \d+ "),
    re.compile(r"^monitor error"),
    re.compile(r"^HIT-(READS|DETAIL) "),
)


def normalize(line):
    line = re.sub(r"\(op lines so far \d+\)", "", line)
    line = re.sub(r" in \d+(\.\d+)?(ms|s|µs|ns)\b", "", line)
    line = re.sub(r"finished in \d+(\.\d+)?s", "", line)
    m = re.match(r"^(terminal step \d+ \S+ .*?): (\{.*\})$", line)
    if m:  # the outcome's kind and line, not Spock's other report fields
        try:
            o = json.loads(m.group(2))
            line = f'{m.group(1)}: {o.get("kind")} line {o.get("line")}'
        except Exception:
            pass
    return line.strip()


def controls(path):
    lines = []
    for raw in open(path, errors="replace"):
        raw = raw.rstrip("\n")
        if any(k.match(raw) for k in KEEP):
            lines.append(normalize(raw))
    return lines


def compare(old, new):
    old, new = pathlib.Path(old), pathlib.Path(new)
    rows, bad = [], 0
    names = sorted({p.name for d in (old, new) for p in d.glob("*.txt")})
    for n in names:
        a = (old / n).read_text() if (old / n).exists() else None
        b = (new / n).read_text() if (new / n).exists() else None
        same = a == b
        bad += not same
        rows.append((n, same, a, b))
    print("| result | old (Spock 9053281b, interface) | new (current Spock, effect) | same |")
    print("|---|---|---|---|")
    for n, same, a, b in rows:
        short = lambda t: "missing" if t is None else (t.strip().replace("\n", "<br>") or "empty")
        print(f"| {n} | {short(a)} | {short(b)} | {'yes' if same else '**NO**'} |")
        if not same:
            print(f"::error::parity difference in {n}", file=sys.stderr)
    return 1 if bad else 0


if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "search":
        print(json.dumps(search(sys.argv[2]), sort_keys=True))
    elif cmd == "controls":
        print("\n".join(controls(sys.argv[2])))
    elif cmd == "compare":
        sys.exit(compare(sys.argv[2], sys.argv[3]))
    else:
        sys.exit(__doc__)
