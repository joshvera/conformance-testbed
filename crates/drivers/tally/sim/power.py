"""Power of the race confirmation's clauses and its tuning target, from lanes_eval.py
records, with rates measured as DESIGN.md section 8 says (100 reruns of each original and
each final), not read from the oracle. Resamples originals with replacement.
python3 -I power.py results/C10-s1.jsonl results/C10-s2.jsonl ...
"""
import json, math, random, statistics as st, sys
from collections import defaultdict

ARM = 'A1nb'; BASE = 'R5_1'


def binom(g, n, p):
    return sum(g.random() < p for _ in range(n))


def sign_p(n, k):
    """One-sided exact sign test: P(X <= k), X ~ Bin(n, 1/2)."""
    return sum(math.comb(n, i) for i in range(k + 1)) / 2 ** n


def rare_measured(g, r, arm, o):
    """Final kept the race (a fired lost_incr among its reruns) and its measured rate is
    below a quarter of the original's."""
    f = r[arm]
    hits = binom(g, 100, f['p'])
    seen = g.random() < 1 - (1 - f['p_race']) ** 100
    return seen and hits < 0.25 * o


def power_d(R, N, reps, seed=3):
    g = random.Random(seed); w = 0
    for _ in range(reps):
        x = y = 0
        for _ in range(N):
            r = g.choice(R); o = binom(g, 100, r['p0'])
            a = rare_measured(g, r, BASE, o); b = rare_measured(g, r, ARM, o)
            x += a and not b; y += b and not a
        w += (x + y > 0) and sign_p(x + y, y) <= 0.05
    return w / reps


def power_c(R, N=400, reps=2000, seed=5):
    g = random.Random(seed); d = [r[ARM]['len'] - r[BASE]['len'] for r in R]; w = 0
    for _ in range(reps):
        S = [g.choice(d) for _ in range(N)]
        w += st.mean(S) + 1.96 * st.stdev(S) / math.sqrt(N) < 0.5
    return w / reps


def tuning(R, reps=2000, seed=11):
    """Share of originals failing >= 16 of 20 reruns, and P(>= 20 of a 50 sample do)."""
    def p16(p):
        return sum(math.comb(20, i) * p ** i * (1 - p) ** (20 - i) for i in range(16, 21))
    share = st.mean(p16(r['p0']) for r in R)
    g = random.Random(seed); ok = 0
    for _ in range(reps):
        ok += sum(g.random() < p16(g.choice(R)['p0']) for _ in range(50)) >= 20
    return share, ok / reps


cells = defaultdict(list)
for f in sys.argv[1:]:
    for l in open(f):
        r = json.loads(l); cells[r['cell']].append(r)
for c in sorted(cells, key=lambda c: int(c[1:])):
    R = cells[c]
    share, ok = tuning(R)
    print(f"{c}: n={len(R)}  tuning: share >=16/20 {share:.2f}, P(>=40% of 50) {ok:.2f}  "
          f"(c) {ARM} power at 400 {power_c(R):.2f}  "
          f"(d) power 1000 {power_d(R, 1000, 300):.2f}, 2000 {power_d(R, 2000, 200):.2f}", flush=True)
