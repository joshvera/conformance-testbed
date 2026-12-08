"""Acceptance rules compared on lane programs (DESIGN.md rev 5, section 5).

Operations (section 3): truncate at the accepting run's failing round; delete one round
(the same index in both lanes) from the back; delete one input from the back,
round-robin over lanes; repeat until a pass deletes nothing. Every arm uses them; arms
differ only in when a candidate is accepted. Target signature: 'incr'.

Usage: python3 -I lanes_eval.py N SEED [CELL ...]
"""
import json, math, os, random, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lanes_sim import rate, run, walk

TARGET = 'incr'
CELLS = {
    'C1': ({'A': 0.5, 'B': 0.5}, 0.5, 0.0),
    'C2': ({'A': 0.2, 'B': 0.2}, 0.5, 0.0),
    'C3': ({'A': 0.5, 'B': 0.05}, 0.5, 0.0),
    'C4': ({'A': 0.5, 'B': 0.5}, 0.5, 0.01),
    'C5': ({'A': 0.2, 'B': 0.2}, 0.5, 0.01),
    'C6': ({'A': 0.5, 'B': 0.05}, 0.5, 0.01),
    # where a threshold scaled by p0 should matter: A near-certain, B common but rare
    # against p0 (0.2 < 0.25 * 1)
    'C7': ({'A': 1.0, 'B': 0.2}, 0.5, 0.0),
    'C8': ({'A': 1.0, 'B': 0.2}, 0.5, 0.01),
    # the race confirmation's planned noise level (section 8)
    'C9': ({'A': 0.5, 'B': 0.5}, 0.5, 0.03),
    'C10': ({'A': 1.0, 'B': 0.2}, 0.5, 0.03),
}


def length(P):
    return sum(len(l) for l in P)


def trunc(P, r):
    return tuple(l[:r + 1] for l in P)


def overlap(P, r):
    """A3's refinement, read from the logs: the failing round's two lines are incr on one key."""
    a = [l[r] for l in P if r < len(l)]
    return len(a) == 2 and a[0] == a[1] and a[0][0] == 'i'


# Arms: (calibration, tries t, confirm hits h, bail policy, restarts).
#   calibration None: t and h fixed; 'fixed3': Bombadil's 3 runs; 'adaptive': until 3 hits
#   or 20 runs. h = 0: no confirmation. Confirmations re-run the prefix truncated at the
#   first hit's failing round (Bombadil confirms `executed`). bail 'score': a calibration
#   with 0 hits ends the shrink (scored unshrunk); 'fallback': continue as A0; 'r5_1':
#   continue as R5_1 (5 tries, 1 of 5 confirmations).
#   restarts k: after the search ends, clear the cache and search again, up to k passes.
ARMS = {
    'A0':   (None, 1, 0, None, 1),
    'A0k5': (None, 1, 0, None, 5),
    'R5_1': (None, 5, 1, None, 1),
    'A1':   ('fixed3', None, None, 'score', 1),
    'A1f':  ('fixed3', None, None, 'fallback', 1),
    'A4':   ('adaptive', None, None, 'score', 1),
    'A1nb': ('fixed3', None, None, 'r5_1', 1),
    'A4nb': ('adaptive', None, None, 'r5_1', 1),
}
SEEDS = {name: j + 1 for j, name in enumerate(ARMS)}


class Arm:
    def __init__(self, name, cell, rng):
        self.name, self.cell, self.rng = name, cell, rng
        self.cal, self.t, self.h, self.bail, self.restarts = ARMS[name]
        self.runs = 0; self.cache = {}

    def sig(self, P):
        q, qt, eps = self.cell
        s, cause, r = run(P, q, qt, eps, self.rng); self.runs += 1
        return s == TARGET, r

    def calibrate(self, P):
        if self.cal is None:
            return True
        hits = []
        if self.cal == 'adaptive':
            while sum(hits) < 3 and len(hits) < 20:
                hits.append(self.sig(P)[0])
        else:
            hits = [self.sig(P)[0] for _ in range(3)]
        if sum(hits) == 0:
            if self.bail == 'fallback':
                self.t, self.h = 1, 0
                return True
            if self.bail == 'r5_1':
                self.t, self.h = 5, 1
                return True
            return False
        r = sum(hits) / len(hits)
        self.t = 1 if r >= 1 else min(5, max(1, math.ceil(math.log(0.1) / math.log(1 - r))))
        self.h = min(5, max(1, math.ceil(0.25 * r * 5)))
        return True

    def accept(self, P):
        """(accepted, failing round of the first hit)."""
        if P in self.cache:
            return self.cache[P]
        res = (False, None)
        for _ in range(self.t):
            hit, r = self.sig(P)
            if not hit:
                continue
            if self.h == 0:
                res = (True, r)
            else:
                Q = trunc(P, r); h = n = 0
                while n < 5:
                    n += 1; h += self.sig(Q)[0]
                    if h >= self.h:
                        res = (True, r); break
                    if n - h > 5 - self.h:
                        break
            break
        self.cache[P] = res
        return res


class Oracle:
    """O: accept iff the candidate can still fail by the race; F: iff P(target) >= 0.25 p0."""
    def __init__(self, name, cell, p0):
        self.name, self.cell, self.p0 = name, cell, p0; self.runs = 0; self.cache = {}

    def accept(self, P):
        if P not in self.cache:
            q, qt, eps = self.cell
            d = rate(P, q, qt, eps)
            ok = d.get((TARGET, 'race'), 0) > 0 if self.name == 'O' else \
                sum(v for (s, _), v in d.items() if s == TARGET) >= 0.25 * self.p0
            # the failing round: the last round that can hold the target failure
            self.cache[P] = (ok, None)
        return self.cache[P]


def shrink(P, r0, arm):
    P = trunc(P, r0)
    if not getattr(arm, 'calibrate', lambda P: True)(P):
        return P, 'bail'
    for _ in range(getattr(arm, 'restarts', 1)):
        arm.cache = {}
        P = search(P, arm)
    return P, 'ok'


def search(P, arm):
    changed = True
    while changed:
        changed = False
        # delete one round, from the back
        i = max(len(l) for l in P)
        while i > 0:
            i -= 1
            C = tuple(l[:i] + l[i + 1:] for l in P)
            if length(C) == 0:
                continue
            ok, r = arm.accept(C)
            if ok:
                P = trunc(C, r) if r is not None else C; changed = True
                i = min(i, max(len(l) for l in P))
        # delete one input, from the back, round-robin over lanes
        i = max(len(l) for l in P)
        while i > 0:
            i -= 1
            for lane in (0, 1):
                if i >= len(P[lane]):
                    continue
                C = tuple(l[:i] + l[i + 1:] if j == lane else l for j, l in enumerate(P))
                if length(C) == 0:
                    continue
                ok, r = arm.accept(C)
                if ok:
                    P = trunc(C, r) if r is not None else C; changed = True
                    i = min(i, max(len(l) for l in P))
                    break
    return P


def originals(cell, n, rng):
    q, qt, eps = cell; out = []
    while len(out) < n:
        P = walk(rng)
        s, cause, r = run(P, q, qt, eps, rng)
        if s == TARGET:
            out.append((P, r))
    return out


def main():
    n, seed = int(sys.argv[1]), int(sys.argv[2])
    cells = sys.argv[3:] or list(CELLS)
    for c in cells:
        cell = CELLS[c]; q, qt, eps = cell
        rng = random.Random(seed * 7919 + int(c[1:]))
        for k, (P, r0) in enumerate(originals(cell, n, rng)):
            T = trunc(P, r0)
            d0 = rate(T, q, qt, eps)
            p0 = sum(v for (s, _), v in d0.items() if s == TARGET)
            rec = {'cell': c, 'orig': k, 'len0': length(T), 'p0': p0,
                   'race0': d0.get((TARGET, 'race'), 0)}
            for name in ('O', 'F', *ARMS):
                arm = Oracle(name, cell, p0) if name in 'OF' else \
                    Arm(name, cell, random.Random(seed * 1000003 + k * 101 + SEEDS[name]))
                F, how = shrink(P, r0, arm)
                d = rate(F, q, qt, eps)
                p = sum(v for (s, _), v in d.items() if s == TARGET)
                rec[name] = {'len': length(F), 'bail': how == 'bail', 'runs': arm.runs,
                             'race': d.get((TARGET, 'race'), 0) > 0, 'p': p,
                             'p_race': d.get((TARGET, 'race'), 0)}
            print(json.dumps(rec), flush=True)


if __name__ == '__main__':
    main()
