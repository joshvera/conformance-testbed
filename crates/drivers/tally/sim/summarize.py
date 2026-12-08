"""Summarize lanes_eval.py output, pooling files of the same cell:
python3 -I summarize.py results/*.jsonl"""
import json, math, statistics as st, sys
from collections import defaultdict
ARMS = ['O', 'F', 'A0', 'A0k5', 'R5_1', 'A1', 'A1f', 'A4', 'A1nb', 'A4nb']


def ci(xs):
    return st.mean(xs), 1.96 * st.stdev(xs) / math.sqrt(len(xs))


cells = defaultdict(list)
for f in sys.argv[1:]:
    for l in open(f):
        r = json.loads(l); cells[r['cell']].append(r)
for c in sorted(cells):
    R = cells[c]; H = [r for r in R if r['race0'] > 0]
    print(f"{c}: n={len(R)} (held the race: {len(H)}), truncated len median {st.median(r['len0'] for r in R)}, p0 median {st.median(r['p0'] for r in R):.2f}")
    print("  arm  | len mean | drift to noise | rare, race kept | bail | runs mean | pin 3/3")
    for a in ARMS:
        x = [r[a] for r in R]; xh = [r[a] for r in H]
        rare = sum(v['race'] and v['p'] < 0.25 * r['p0'] for v, r in zip(x, R)) / len(R)
        print(f"  {a:4} | {st.mean(v['len'] for v in x):5.2f} | {sum(not v['race'] for v in xh)/len(H):.3f} | {rare:.3f} | "
              f"{sum(v['bail'] for v in x)/len(R):.3f} | {st.mean(v['runs'] for v in x):5.0f} | {st.mean(v['p']**3 for v in x):.2f}")
    for a, b in (('A1nb', 'R5_1'), ('A4nb', 'R5_1'), ('A1nb', 'A4nb'), ('A4', 'R5_1'), ('A1f', 'R5_1'), ('R5_1', 'A0'), ('A0k5', 'A0')):
        dl = ci([r[a]['len'] - r[b]['len'] for r in R])
        dn = ci([(not r[a]['race']) - (not r[b]['race']) for r in H])
        dr = ci([(r[a]['race'] and r[a]['p'] < 0.25 * r['p0']) - (r[b]['race'] and r[b]['p'] < 0.25 * r['p0']) for r in R])
        rr = st.mean(r[a]['runs'] for r in R) / st.mean(r[b]['runs'] for r in R)
        dp = st.mean(r[a]['p'] - r[b]['p'] for r in R)
        print(f"  {a}-{b}: len {dl[0]:+.2f}±{dl[1]:.2f}, drift {dn[0]:+.3f}±{dn[1]:.3f}, rare {dr[0]:+.3f}±{dr[1]:.3f}, final rate {dp:+.3f}, runs x{rr:.2f}")
