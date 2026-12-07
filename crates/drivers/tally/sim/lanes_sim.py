"""Program-level simulator of the `tally` target in lock-step (`dice`) mode, rev 2.

The object is a lane program for k = 2: two tuples of inputs from Action::all() (7 inputs).
Round r holds each lane's r-th input; a lane with no input left idles at the barrier.
Semantics (DESIGN.md rev 2, section 4):
  - serial order of a round's two lines: uniform, fresh entropy;
  - lost_incr: two incr(k) in one round fire with q[k]: both read the old value, both show
    and write read+1;
  - torn_move: a move(x, y), x != y, and a sum in one round fire with q_t: sum sees x debited
    and y not credited;
  - dropped_write: each incr writes nothing with eps, and shows read+1;
  - refused move(k, k) writes no line;
  - after the last round, the barrier line observes the whole state.
Oracle: the run fails at the first round no serial order of the model explains. Blame: for
each serial order, the first line whose shown value differs; the signature is that line's
action if every order blames the same action, else "mixed". The barrier line's signature
is "barrier". Cause (side channel): "race" if lost_incr fired in the failing round, else
"other".

`rate(P)` is the exact distribution of (signature, cause) by a forward pass over
(model state, store state); `run(P, rng)` samples one run with the same step function.
"""
import itertools, math, random
from collections import defaultdict

M = 4
INPUTS = ['iA', 'iB', 'mAB', 'mBA', 'mAA', 'mBB', 'sum']
KEY = {'A': 0, 'B': 1}


def model_line(s, a):
    """Model step: (new state, shown) or None if refused."""
    if a[0] == 'i':
        k = KEY[a[1]]
        t = list(s); t[k] = (t[k] + 1) % M
        return tuple(t), t[k]
    if a[0] == 'm':
        x, y = KEY[a[1]], KEY[a[2]]
        if x == y:
            return None
        t = list(s); t[x] = (t[x] - 1) % M; t[y] = (t[y] + 1) % M
        return tuple(t), (t[x], t[y])
    return s, s


def lines(P, r):
    out = []
    for lane in P:
        if r < len(lane) and model_line((0, 0), lane[r]) is not None:
            out.append(lane[r])
    return out


def branches(ln, q, q_t, eps):
    """Every (prob, order, fire, torn, drops) for one round."""
    orders = list(itertools.permutations(range(len(ln)))) or [()]
    racy = len(ln) == 2 and ln[0] == ln[1] and ln[0][0] == 'i'
    tornable = len(ln) == 2 and 'sum' in ln and any(a[0] == 'm' for a in ln)
    fires = [(True, q[ln[0][1]]), (False, 1 - q[ln[0][1]])] if racy else [(False, 1.0)]
    torns = [(True, q_t), (False, 1 - q_t)] if tornable else [(False, 1.0)]
    incr_idx = [i for i, a in enumerate(ln) if a[0] == 'i']
    for o in orders:
        po = 1 / len(orders)
        for f, pf in fires:
            for t, pt in torns:
                for drops in itertools.product([True, False], repeat=len(incr_idx)):
                    pd = 1.0
                    for d in drops:
                        pd *= eps if d else 1 - eps
                    p = po * pf * pt * pd
                    if p > 0:
                        yield p, o, f, t, dict(zip(incr_idx, drops))


def store_round(st, ln, o, fire, torn, drops):
    """Store's shown values per line (by index) and new state."""
    st = list(st); shown = {}
    if fire:  # both incr read the old value
        k = KEY[ln[0][1]]; read = st[k]
        for i in (0, 1):
            shown[i] = (read + 1) % M
        if not all(drops.get(i) for i in (0, 1)):
            st[k] = (read + 1) % M
        return tuple(st), shown
    if torn:
        mi = 0 if ln[0][0] == 'm' else 1; si = 1 - mi
        x, y = KEY[ln[mi][1]], KEY[ln[mi][2]]
        mid = list(st); mid[x] = (mid[x] - 1) % M
        shown[si] = tuple(mid)
        st[x] = (st[x] - 1) % M; st[y] = (st[y] + 1) % M
        shown[mi] = (st[x], st[y])
        return tuple(st), shown
    for i in o:
        a = ln[i]
        if a[0] == 'i':
            k = KEY[a[1]]; v = (st[k] + 1) % M
            shown[i] = v
            if not drops.get(i):
                st[k] = v
        elif a[0] == 'm':
            x, y = KEY[a[1]], KEY[a[2]]
            st[x] = (st[x] - 1) % M; st[y] = (st[y] + 1) % M
            shown[i] = (st[x], st[y])
        else:
            shown[i] = tuple(st)
    return tuple(st), shown


def judge(sm, ln, shown):
    """(new model state, None) if some order explains, else (None, signature)."""
    blamed = set(); new = None
    for o in itertools.permutations(range(len(ln))):
        s = sm; bad = None
        for i in o:
            s2, v = model_line(s, ln[i])
            if v != shown[i]:
                bad = ln[i]; break
            s = s2
        if bad is None:
            new = s; break
        blamed.add('incr' if bad[0] == 'i' else 'move' if bad[0] == 'm' else 'sum')
    if new is not None:
        return new, None
    return None, blamed.pop() if len(blamed) == 1 else 'mixed'


def rounds(P):
    return max((len(l) for l in P), default=0)


def rate(P, q, q_t, eps):
    """Exact {(signature, cause): prob}; ('pass', None) included."""
    dist = {((0, 0), (0, 0)): 1.0}; out = defaultdict(float)
    for r in range(rounds(P)):
        ln = lines(P, r); nxt = defaultdict(float)
        for (sm, ss), p in dist.items():
            for pb, o, f, t, d in branches(ln, q, q_t, eps):
                ss2, shown = store_round(ss, ln, o, f, t, d)
                sm2, sig = judge(sm, ln, shown)
                if sig:
                    out[(sig, 'race' if f else 'other')] += p * pb
                else:
                    nxt[(sm2, ss2)] += p * pb
        dist = nxt
    for (sm, ss), p in dist.items():
        out[('pass', None) if sm == ss else ('barrier', 'other')] += p
    return dict(out)


def run(P, q, q_t, eps, rng):
    """One sampled run: (signature, cause, failing round) or ('pass', None, None)."""
    sm = ss = (0, 0)
    for r in range(rounds(P)):
        ln = lines(P, r)
        u = rng.random(); acc = 0.0
        for pb, o, f, t, d in branches(ln, q, q_t, eps):
            acc += pb
            if u < acc:
                break
        ss, shown = store_round(ss, ln, o, f, t, d)
        sm, sig = judge(sm, ln, shown)
        if sig:
            return sig, ('race' if f else 'other'), r
    return ('pass', None, None) if sm == ss else ('barrier', 'other', rounds(P) - 1)


def walk(rng, n=15):
    return tuple(tuple(rng.choice(INPUTS) for _ in range(n)) for _ in range(2))


def self_check():
    """Sampler against the exact pass, and closed forms on small programs."""
    q = {'A': 0.5, 'B': 0.05}
    P = (('iA',), ('iA',))
    assert abs(rate(P, q, 0, 0)[('incr', 'race')] - 0.5) < 1e-12
    P = (('iB',), ('iB',))
    assert abs(rate(P, q, 0, 0)[('incr', 'race')] - 0.05) < 1e-12
    P = (('mAB',), ('sum',))
    assert abs(rate(P, q, 0.5, 0)[('sum', 'other')] - 0.5) < 1e-12
    # the reviewer's example: m = 1 but torn first in round 0
    P = (('mAB', 'iA'), ('sum', 'iA'))
    assert abs(rate(P, {'A': 0.5, 'B': 0.5}, 0.5, 0)[('incr', 'race')] - 0.25) < 1e-12
    rng = random.Random(3)
    for _ in range(20):
        P = walk(rng, 6)
        ex = rate(P, q, 0.5, 0.05)
        n = 20000; c = defaultdict(int)
        for _ in range(n):
            s, cause, _ = run(P, q, 0.5, 0.05, rng); c[(s, cause)] += 1
        for k, p in ex.items():
            se = math.sqrt(max(p * (1 - p), 1e-9) / n)
            assert abs(c[k] / n - p) < 5 * se + 1e-3, (P, k, c[k] / n, p)
    print("self-check ok")


if __name__ == '__main__':
    self_check()
