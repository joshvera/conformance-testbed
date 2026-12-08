"""eval/triage18.json from the committed replies eval/triage18/ID.N.txt (N = 1, 2, 3): the
label is each reply's last non-empty line; the majority wins, and no majority means real."""
import json, sys
from collections import Counter
from pathlib import Path
R = Path(__file__).resolve().parents[2]
WORDS = ("equivalent", "not_behavioural", "real")
out, bad = {}, []
for mid in json.loads((R / "eval/stage3_18.json").read_text())["triage"]:
    votes = []
    for n in (1, 2, 3):
        p = R / f"eval/triage18/{mid}.{n}.txt"
        lines = [l.strip().strip("*`.").lower() for l in p.read_text().splitlines() if l.strip()] if p.exists() else []
        if not lines or lines[-1] not in WORDS:
            bad.append(f"{mid}.{n}")
            votes.append(None)
        else:
            votes.append(lines[-1])
    top, k = Counter(v for v in votes if v).most_common(1)[0] if any(votes) else (None, 0)
    out[mid] = {"verdict": top if k >= 2 else "real", "votes": votes}
if bad:
    sys.exit("replies missing or without a label line: " + ", ".join(bad))
(R / "eval/triage18.json").write_text(json.dumps(out, indent=1) + "\n")
print(json.dumps(Counter(v["verdict"] for v in out.values())))
