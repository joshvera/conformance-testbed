#!/usr/bin/env python3
"""Summarize a run_chunked.py clean campaign: verdicts, diverging action, refusals, raw_file_len."""
import collections, json, sys

for path in sys.argv[1:]:
    d = json.load(open(path))
    runs = d["runs"]
    ws = [w for r in runs for w in r["walks"]]
    rej = [w for w in ws if w["verdict"] != "pass"]
    full = lambda w: w.get("full", w["detail"])
    print(f"== {path}")
    print("totals:", {k: d["summary"][k] for k in ("walks", "lines", "ops", "lines_with_ops", "power_losses")})
    print("verdicts:", dict(collections.Counter(w["verdict"] for w in ws).most_common()))
    print("diverges at (rejected walks with a trace line):",
          dict(collections.Counter(w.get("at") for w in rej if w["line"] is not None).most_common()))
    print("rejected with no trace line (pure refusals):", sum(w["line"] is None for w in rej))
    print("refused at (pure refusals):", dict(collections.Counter(
        full(w).split("refused ", 1)[1].split(" ", 1)[0] for w in rej
        if w["line"] is None and "refused " in full(w)).most_common()))
    print("any refusal (incl. after divergence):", sum("refused " in full(w) for w in rej))
    print("'check_integrity found the database corrupt':",
          sum("check_integrity found the database corrupt" in full(w) for w in rej))
    print("other refusal messages (top 5):", dict(collections.Counter(
        full(w)[full(w).index("Refused(") :][:90] for w in rej
        if "Refused(" in full(w) and "found the database corrupt" not in full(w)).most_common(5)))
    print("mention raw_file_len:", sum("raw_file_len" in full(w) for w in rej))
    print("broken chunks:", len(d["summary"]["broken"]), "nonzero-exit chunks w/o walks:",
          sum(1 for r in runs if not r["walks"]))
    print("sum of chunk seconds:", round(sum(r["seconds"] for r in runs)), "max chunk:", max(r["seconds"] for r in runs))
