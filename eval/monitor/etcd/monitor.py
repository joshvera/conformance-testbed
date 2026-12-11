#!/usr/bin/env python3
"""The F0021 lattice monitor over scraped etcd status samples (PREREG.md).

Each sample is (member, applied index i, revision r). Each raft entry raises the revision by at
most one, so for any two samples with i <= j, from any members: 0 <= s - r <= j - i. The check
is pairwise over the set of samples seen so far, so order and duplicates don't matter, and a
lost sample only hides evidence. Reports the first violation in arrival order.

A status read is not atomic: etcd raises the revision before it sets the applied index, so a
sample can show at most one entry's revision ahead of its index. --slack 1 allows that tear on
each sample (a post-hoc variant, RESULTS.md); the pre-registered monitor is --slack 0.

usage: monitor.py RUN_DIR [--slack N]  -> JSON on stdout
"""
import bisect
import json
import os
import sys


def main():
    d = sys.argv[1]
    slack = int(sys.argv[3]) if len(sys.argv) > 3 and sys.argv[2] == "--slack" else 0
    # For each applied index, the lowest and highest revision seen (a lattice: min/max).
    lo, hi = {}, {}
    idx = []
    first = None
    n = 0
    with open(os.path.join(d, "samples.jsonl")) as f:
        for line in f:
            try:
                s = json.loads(line)
            except ValueError:
                continue
            n += 1
            i, r = s["applied"], s["revision"]
            if i == 0:
                continue
            if i not in lo:
                bisect.insort(idx, i)
                lo[i], hi[i] = r, r
            lo[i], hi[i] = min(lo[i], r), max(hi[i], r)
            if first is not None:
                continue
            # Neighbours bound r from both sides: compare with the nearest indexes.
            k = bisect.bisect_left(idx, i)
            bad = None
            if hi[i] - lo[i] > slack:
                bad = ("same_index", i, lo[i], hi[i])
            for j in idx[max(0, k - 3):k]:          # j < i: 0 <= r - rev(j) <= i - j
                if lo[i] + slack < hi[j] or hi[i] - lo[j] > i - j + slack:
                    bad = ("below", j, lo[j], hi[j])
            for j in idx[k + 1:k + 4]:              # j > i: 0 <= rev(j) - r <= j - i
                if lo[j] + slack < hi[i] or hi[j] - lo[i] > j - i + slack:
                    bad = ("above", j, lo[j], hi[j])
            if bad:
                first = {"t": s["t"], "member": s["member"], "applied": i, "revision": r, "against": bad}
    print(json.dumps({"samples": n, "violation": first}))


if __name__ == "__main__":
    main()
