#!/usr/bin/env python3
"""The F0021 monitor over scraped JetStream replica states (PREREG.md).

Each sample is one server's own copy of the stream: messages, first_seq, last_seq,
num_deleted. The workload never deletes, so:
  P1 (no hole)  num_deleted = 0 and messages = last_seq - first_seq + 1
  P2 (no loss)  per server, in sample order, messages never decreases
P1 is a check of one sample. P2 keeps one number per server (a max: a lattice), so a lost
sample only hides evidence. Reports the first violation and counts all of them.

usage: monitor.py RUN_DIR  -> JSON on stdout
"""
import json
import os
import sys


def main():
    d = sys.argv[1]
    high = {}
    first, n, count = None, 0, {"hole": 0, "loss": 0}
    with open(os.path.join(d, "samples.jsonl")) as f:
        for line in f:
            try:
                s = json.loads(line)
            except ValueError:
                continue
            n += 1
            m = s["messages"]
            bad = None
            if s["num_deleted"] != 0 or (m and m != s["last_seq"] - s["first_seq"] + 1):
                bad = "hole"
            elif m < high.get(s["server"], 0):
                bad = "loss"
            high[s["server"]] = max(high.get(s["server"], 0), m)
            if bad:
                count[bad] += 1
                if first is None:
                    first = {"t": s["t"], "server": s["server"], "kind": bad, "sample": s,
                             "before": high[s["server"]]}
    print(json.dumps({"samples": n, "violation": first, "violations": count}))


if __name__ == "__main__":
    main()
