import sys, itertools
sys.path.insert(0, sys.argv[1])
from lanes_sim import model_line, judge, INPUTS, M
def act(a): return 'incr' if a[0]=='i' else 'move' if a[0]=='m' else 'sum'
def furthest(sm, ln, shown):
    # spock breadth search over one round: layers of cuts (sets of matched line indexes)
    layer = {frozenset(): sm}
    while True:
        nxt = {}; frontier = []
        for cut, s in layer.items():
            if len(cut) == len(ln): return s, None
            blocked = []
            for i in range(len(ln)):
                if i in cut: continue
                s2, v = model_line(s, ln[i])
                if v == shown[i]: nxt[cut | {i}] = s2
                else: blocked.append(i)
            frontier.append(blocked)
        if not nxt:
            acts = {act(ln[i]) for b in frontier for i in b}
            return None, acts.pop() if len(acts) == 1 else 'mixed'
        layer = nxt
vals = lambda a: list(range(M)) if a[0]=='i' else list(itertools.product(range(M), repeat=2))
lines_ok = [a for a in INPUTS if model_line((0,0), a) is not None]
n = bad = 0
for sm in itertools.product(range(M), repeat=2):
    for k in (1, 2):
        for ln in itertools.product(lines_ok, repeat=k):
            for sh in itertools.product(*[vals(a) for a in ln]):
                shown = dict(enumerate(sh)); n += 1
                a, b = judge(sm, list(ln), shown), furthest(sm, list(ln), shown)
                if (a[1] != b[1]) or (a[1] is None and a[0] != b[0]): bad += 1
print(n, "cases,", bad, "disagree")
