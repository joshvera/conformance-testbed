#!/usr/bin/env python3
"""Gate 4 (flaky-target DESIGN.md rev 6, section 7): does the real `dice` store, its logs
and `spock trace` give the simulator's per-signature rates?

    python3 -I scripts/gate4.py OUT/gate4-EPS.json [...]

For each program, the simulator's exact distribution over signatures (`sim/lanes_sim.py`
`rate`, causes summed) against the observed counts: a chi-square over the signatures, cells
with expected count below 5 merged into one; the per-program statistics and degrees of
freedom are summed, and the sum is tested against chi-square at 1%. Also reports the side
channel: runs where something fired and the run passed, and failures with nothing fired.
"""
import json
import math
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "sim"))
from lanes_sim import rate  # noqa: E402


def chi2_sf(x, k):
    if x <= 0:
        return 1.0
    a, t = k / 2.0, x / 2.0
    term = total = 1.0 / a
    n = 1
    while term > total * 1e-15 and n < 100000:
        term *= t / (a + n)
        total += term
        n += 1
    return max(0.0, 1.0 - total * math.exp(-t + a * math.log(t) - math.lgamma(a)))


def one(path):
    d = json.load(open(path))
    q = {"A": d["q"][0], "B": d["q"][1]}
    stat = dof = 0
    worst = []
    fired_passed = failed_unfired = 0
    for p in d["programs"]:
        prog = tuple(tuple(l) for l in p["program"])
        exact = {}
        for (sig, _cause), pr in rate(prog, q, d["q_t"], d["eps"]).items():
            exact[sig] = exact.get(sig, 0.0) + pr
        n = sum(p["counts"].values())
        sigs = set(exact) | set(p["counts"])
        unexpected = [s for s in sigs if exact.get(s, 0) == 0 and p["counts"].get(s, 0) > 0]
        cells = []
        small_e = small_o = 0.0
        for s in sigs:
            e = n * exact.get(s, 0.0)
            o = p["counts"].get(s, 0)
            if e < 5:
                small_e += e
                small_o += o
            else:
                cells.append((e, o))
        if small_e > 0:
            cells.append((small_e, small_o))
        x = sum((o - e) ** 2 / e for e, o in cells)
        k = len(cells) - 1
        stat += x
        dof += k
        worst.append((x / max(k, 1), p["counts"], {s: round(n * v, 1) for s, v in exact.items()}, unexpected))
        fired_passed += p["fired_but_passed"]
        failed_unfired += p["failed_without_firing"]
    worst.sort(key=lambda w: -w[0])
    pv = chi2_sf(stat, dof)
    print(f"## {os.path.basename(path)}: eps {d['eps']}, {len(d['programs'])} programs x {d['runs']} runs")
    print(f"- chi-square {stat:.1f} on {dof} df, p = {pv:.4f}: {'pass' if pv >= 0.01 else 'FAIL'} at 1%")
    print(f"- runs where a bug fired and the run passed: {fired_passed}")
    print(f"- failures with nothing fired: {failed_unfired}")
    print("- worst three programs (chi-square per df; observed; expected; signatures the simulator gives 0):")
    for w in worst[:3]:
        print(f"  - {w[0]:.2f}: {w[1]} vs {w[2]} {w[3] or ''}")
    return pv >= 0.01


if __name__ == "__main__":
    ok = all([one(p) for p in sys.argv[1:]])
    sys.exit(0 if ok else 1)
