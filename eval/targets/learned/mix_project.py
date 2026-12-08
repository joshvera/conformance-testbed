#!/usr/bin/env python3
"""Projection of the mix decision (mix/PREREG.md) from section 6's results (s6/*.json, the
old seeds). This is the training side: it chose P_FIXED, the MIXA p rule (C_NOISE, RATIO_SPEND, P_CAP), GAIN_GM and SATURATED, and it gives the
predicted pass rates the pre-registration states. It is not evidence for the mix.

  mix_project.py [S6_DIR] [--trials 200] [--seed 1]

Model: W60's true rate per goal is the mean of section 6's samples A and B; L_k's true rate
is section 6's L60 seed k. Every count is drawn binomially (n = 4,000; the mix as the sum of
its L and W60 parts; MIXA's p from M simulated estimation walks per arm); the pooled unit is
drawn as one binomial at its own rate. It reuses mix.assess and mix.verdict unchanged.
"""
import json
import math
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lw  # noqa: E402
import mix  # noqa: E402
import s6  # noqa: E402


def simulate(res, rng):
    n, c = res["walks"], res["counts"]
    a, b = c["w60_a"], c["w60_b"]
    w = {g: (a.get(g, 0) + b.get(g, 0)) / (2 * n) for g in sorted(set(a) | set(b))}
    ls = [{g: c[f"l60_{k}"].get(g, 0) / n for g in w} for k in range(mix.SEEDS)]
    p = res["pooled"]
    pw = (p["w60_a"] + p["w60_b"]) / (2 * n)
    pl = [p[f"l60_{k}"] / n for k in range(mix.SEEDS)]
    draw = lambda rates, m: {g: int(rng.binomial(m, r)) for g, r in rates.items()}  # noqa: E731
    counts = {"w60_a": draw(w, n), "w60_b": draw(w, n)}
    pooled = {"w60_a": int(rng.binomial(n, pw)), "w60_b": int(rng.binomial(n, pw))}
    est_w = draw(w, mix.M)
    ps = []
    for k in range(mix.SEEDS):
        pa, _ = mix.adaptive_p(est_w, draw(ls[k], mix.M), mix.M)
        ps.append(pa)
        for arm, frac in (("mix10", mix.P_FIXED), ("mixa", pa), ("l60", 1.0)):
            nl = round(frac * n)
            counts[f"{arm}_{k}"] = {g: int(rng.binomial(nl, ls[k][g]) + rng.binomial(n - nl, w[g]))
                                    for g in w}
            pooled[f"{arm}_{k}"] = int(rng.binomial(nl, pl[k]) + rng.binomial(n - nl, pw))
    below = sorted(g for g, h in counts["w60_a"].items() if 0 < h < s6.FLOOR * n)
    return dict(res, counts=counts, pooled=pooled, below_floor=below), ps


def main():
    argv = sys.argv[1:]
    d = argv[0] if argv and not argv[0].startswith("--") else str(Path(__file__).parent / "s6")
    trials, seed = lw.opt(argv, "--trials", 200), lw.opt(argv, "--seed", 1)
    rng = np.random.default_rng(seed)
    data = [json.load(open(f)) for f in sorted(Path(d).glob("*.json"))]
    data = [r for r in data if r["target"] not in s6.DECIDED_EXCEPT]
    tally = {arm: {"no_regress": 0, "useful": 0, "enters": 0, "fails": {}, "gm": []}
             for arm in mix.DECIDED_ARMS}
    ps = {}
    for _ in range(trials):
        sims = []
        for r in data:
            sim, p = simulate(r, rng)
            sims.append(sim)
            ps.setdefault(r["target"], []).extend(p)
        for arm in mix.DECIDED_ARMS:
            failed, gains = [], []
            for sim in sims:
                bad, gain = mix.assess(sim, arm)
                if bad:
                    failed.append(sim["target"])
                if gain is not None:
                    gains.append(gain)
            v = mix.verdict(failed, gains)
            t = tally[arm]
            for key in ("no_regress", "useful", "enters"):
                t[key] += v[key]
            for x in failed:
                t["fails"][x] = t["fails"].get(x, 0) + 1
            t["gm"].append(v["gain_gm"])
    print(f"{trials} simulated runs over {len(data)} decided targets (from {d})")
    for arm, t in tally.items():
        gm = sorted(t["gm"])
        print(f"{arm}: P(no-regress) {t['no_regress'] / trials:.3f}, P(gain bar) {t['useful'] / trials:.3f}, "
              f"P(enters) {t['enters'] / trials:.3f}; gain geometric mean 5/50/95% "
              f"{gm[len(gm) // 20]:.3f} {gm[len(gm) // 2]:.3f} {gm[len(gm) * 19 // 20]:.3f}; "
              f"targets failing (runs): {dict(sorted(t['fails'].items(), key=lambda x: -x[1]))}")
    print("MIXA p, median per target:",
          ", ".join(f"{t} {np.median(v):.2f}" for t, v in sorted(ps.items())))


if __name__ == "__main__":
    main()
