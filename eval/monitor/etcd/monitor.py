#!/usr/bin/env python3
"""The F0021 lattice monitor over scraped etcd status samples (PREREG.md).

Each sample is (member, applied index i, revision r). Each raft entry raises the revision by at
most one, so for any two samples with i <= j, from any members: 0 <= s - r <= j - i. The check
is pairwise over the set of samples seen so far, so order and duplicates don't matter, and a
lost sample only hides evidence. Reports the first violation in arrival order.

usage: monitor.py RUN_DIR  -> JSON on stdout
"""
import bisect
import json
import os
import sys


def main():
    d = sys.argv[1]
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
            if hi[i] != lo[i]:
                bad = ("same_index", i, lo[i], hi[i])
            for j in idx[max(0, k - 3):k]:          # j < i: 0 <= r - rev(j) <= i - j
                if lo[i] < hi[j] or hi[i] - lo[j] > i - j:
                    bad = ("below", j, lo[j], hi[j])
            for j in idx[k + 1:k + 4]:              # j > i: 0 <= rev(j) - r <= j - i
                if lo[j] < hi[i] or hi[j] - lo[i] > j - i:
                    bad = ("above", j, lo[j], hi[j])
            if bad:
                first = {"t": s["t"], "member": s["member"], "applied": i, "revision": r, "against": bad}
    print(json.dumps({"samples": n, "violation": first}))


if __name__ == "__main__":
    main()
