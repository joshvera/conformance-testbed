#!/usr/bin/env python3
"""Learned walk weights: arms, the learner and random search of
"Learned walk weights target (design).md" (rev 6), on Spock's batch walks.

Every walk goes through one `spock check --cover guards,writes,conditions --json
--walk-plans -` run per chunk of walks (the goals are generated once per run; spock
test-generation 9f6384c and later). Arms read the brief lines (`reached` goal ids); the
learner reads the full lines, which give each goal's first visit and each step's offered
actions.

Usage (SPOCK_BIN=...):
  lw.py arms   SPEC MODEL OUT.json [--n 4000] [--seed0 30000] [--arms d60,d300,s60,...] [--target T]
  lw.py learn  SPEC MODEL OUT.json [--k 0] [--budget 2000] [--cap 16] [--seed-base 20000]
  lw.py search SPEC MODEL OUT.json [--k 0] [--budget 2000] [--seed-base 38000]
Arms: d60, d300, s60, inverse, iterated (from eval/targets/reach/T.json), fixed:NAME=W;NAME=W@L,
learned:FILE@L (a weight file written by `learn` or `search`).
Seeds: calibration for learner seed k is SEED_BASE + 2000k ..; random search likewise from its
base; measurement --seed0 .. --seed0 + n - 1.
"""
import json
import math
import os
import random
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

SPOCK = os.environ.get("SPOCK_BIN", "spock")
FAMILIES = "guards,writes,conditions"
JOBS = int(os.environ.get("JOBS", os.cpu_count() or 4))
STRIDE = 2000  # calibration seeds per learner seed


def _run_plans(spec, model, plans, brief):
    lines = "".join(json.dumps({"seed": s, "steps": n, "weights": w}) + "\n" for s, n, w in plans)
    args = [SPOCK, "check", "--json", "--model", model, "--cover", FAMILIES, "--walk-plans", "-"]
    out = subprocess.run(args + (["--walk-brief"] if brief else []) + [spec],
                         input=lines.encode(), capture_output=True, check=True)
    res = [json.loads(line) for line in out.stdout.splitlines()]
    if len(res) != len(plans):
        sys.exit(f"spock gave {len(res)} walks for {len(plans)} plans: {out.stderr.decode()[-500:]}")
    return res


def walks(spec, model, plans, brief=True):
    """Runs (seed, steps, weights) plans in JOBS chunks; one Spock line per plan, in order."""
    size = max(1, math.ceil(len(plans) / JOBS))
    chunks = [plans[i:i + size] for i in range(0, len(plans), size)]
    with ThreadPoolExecutor(JOBS) as ex:
        return [line for part in ex.map(lambda c: _run_plans(spec, model, c, brief), chunks)
                for line in part]


def first_visits(line):
    """{goal id: index of the step that first reaches it} from a full line (actions included)."""
    c = line["coverage"]
    first = {}
    for fam in ("guards", "writes", "conditions"):
        for g in c.get(fam) or []:
            for row in g.get("rows") or [g]:
                if row.get("status") == "reached":
                    first[row["id"]] = len(row.get("trace") or g.get("trace") or [None]) - 1
    for a in c.get("actions") or []:
        first.setdefault(a["id"], len(a.get("trace") or [None]) - 1)
    return first


def offered_taken(line):
    return [([o["action"] for o in s["offered"]], s["taken"]) for s in line["walk"]["steps"]]


# S60 (eval/RULE.md v4 item 4; crates/harness/src/eval.rs `swarm` on the 3c branch).
class SplitMix64:
    def __init__(self, seed):
        self.s = seed & (2**64 - 1)

    def next(self):
        self.s = (self.s + 0x9E3779B97F4A7C15) & (2**64 - 1)
        z = self.s
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & (2**64 - 1)
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & (2**64 - 1)
        return z ^ (z >> 31)

    def draw(self):
        return (self.next() >> 11) / float(1 << 53)


assert SplitMix64(1234567).next() == 6457827717110365317


def swarm(actions, seed):
    r = SplitMix64(seed)
    while True:
        mask = [r.draw() < 0.5 for _ in actions]
        if any(mask):
            break
    weights = {a: (round(16 ** r.draw()) if m else 0) for a, m in zip(actions, mask)}
    return weights, 30 + math.floor(271 * r.draw())


def spec_actions(spec, model):
    out = subprocess.run([SPOCK, "check", "--json", "--model", model, "--cover", "actions", spec],
                         capture_output=True, check=True)
    c = json.loads(out.stdout)["coverage"]
    names = [a["action"] for a in c["actions"]] + list(c.get("unreachable") or [])
    return list(dict.fromkeys(names))  # coverage order: the learner's draws follow it


def measure(spec, model, arm, seeds):
    """arm(seed) -> (weights, steps). Returns per-goal walk counts and total steps."""
    plans = [(s, *reversed(arm(s))) for s in seeds]
    counts = {}
    for line in walks(spec, model, plans):
        for g in set(line["reached"]):
            counts[g] = counts.get(g, 0) + 1
    return counts, sum(n for _, n, _ in plans)


def luce_fit(steps, actions, cap, iters=50, prior=2.0):
    """Luce choice model, P(a | O) = w_a / sum_O w_b, by maximum a posteriori under the cap
    (Hunter 2004 MM, each weight clipped to the fixed box [1/cap, 1]; the first step is
    centred in the box, as in the gate 3 Fable review's `lp.py box`). Spock picks an action
    among those with a move, then a move, so n_a = 1.
    Prior: `prior` virtual steps that offer every action and take each 1/|A| of the time.
    The box is fixed: the likelihood is scale-free, and rescaling by the largest weight
    instead (rev 6's first implementation) lets an action that is offered rarely and taken
    nearly always (shipper's `tick`) set the scale and squeeze every other weight toward the
    floor (gate 3 Fable review, cause 1)."""
    w = {a: 1.0 for a in actions}
    t = {a: prior / len(actions) for a in actions}
    for _, a in steps:
        t[a] += 1
    centre = 1 / math.sqrt(cap)  # the box's log-centre
    for i in range(iters):
        d = {a: 1e-9 + prior / sum(w.values()) for a in actions}
        for offered, _ in steps:
            tot = sum(w[b] for b in offered)
            for b in offered:
                d[b] += 1 / tot
        w = {a: t[a] / d[a] for a in actions}
        if i == 0:  # centre the first step in the box (geometric mean at the box's log-centre)
            gm = math.exp(sum(math.log(v) for v in w.values()) / len(w))
            w = {a: v / gm * centre for a, v in w.items()}
        w = {a: min(1.0, max(1 / cap, v)) for a, v in w.items()}
    mn = min(w.values())
    return {a: v / mn for a, v in w.items()}


def rarity_scores(reached_sets):
    n = {}
    for r in reached_sets:
        for g in r:
            n[g] = n.get(g, 0) + 1
    return n, [sum(1 / n[g] for g in r) for r in reached_sets]


def learn(spec, model, k, budget=2000, batch=200, elite=0.1, sig=0.7, cap=16, steps=60,
          seed_base=20000):
    actions = spec_actions(spec, model)
    rng = random.Random(1000 + k)
    w = {a: 1.0 for a in actions}
    seed = seed_base + STRIDE * k
    history = []
    for _ in range(budget // batch):
        jit = [{a: min(cap, max(1, w[a] * 2 ** rng.gauss(0, sig))) for a in actions}
               for _ in range(batch)]
        ints = [{a: max(1, round(v)) for a, v in j.items()} for j in jit]
        lines = walks(spec, model, [(seed + i, steps, ints[i]) for i in range(batch)], brief=False)
        seed += batch
        firsts = [first_visits(line) for line in lines]
        n, sc = rarity_scores(firsts)
        elite_steps = []
        for i in sorted(range(batch), key=lambda i: -sc[i])[: int(batch * elite)]:
            if firsts[i]:
                g = min(firsts[i], key=lambda g: (n[g], firsts[i][g]))
                elite_steps += offered_taken(lines[i])[: firsts[i][g]]
        if elite_steps:
            new = luce_fit(elite_steps, actions, cap)
            w = {a: 2 ** (0.7 * math.log2(new[a]) + 0.3 * math.log2(w[a])) for a in actions}
            mn = min(w.values())
            w = {a: min(cap, v / mn) for a, v in w.items()}
        history.append({a: round(v, 2) for a, v in w.items()})
    return {a: max(1, round(v)) for a, v in w.items()}, history


def search(spec, model, k, budget=2000, per=20, steps=60, seed_base=38000):
    """Random search: budget/per random vectors (log-uniform [1, 16], rounded), each walked
    `per` times, best by the learner's rarity-weighted score summed over its walks."""
    actions = spec_actions(spec, model)
    rng = random.Random(5000 + k)
    seed0 = seed_base + STRIDE * k
    cands = [{a: max(1, round(16 ** rng.random())) for a in actions} for _ in range(budget // per)]
    plans = [(seed0 + i * per + j, steps, cands[i]) for i in range(len(cands)) for j in range(per)]
    _, sc = rarity_scores([set(line["reached"]) for line in walks(spec, model, plans)])
    best = max(range(len(cands)), key=lambda i: sum(sc[i * per:(i + 1) * per]))
    return cands[best]


def opt(argv, name, default):
    return type(default)(argv[argv.index(name) + 1]) if name in argv else default


def arm_of(name, actions, target):
    if name in ("d60", "d300"):
        return lambda s: ({}, int(name[1:]))
    if name == "s60":
        return lambda s: swarm(actions, s)
    if name in ("inverse", "iterated", "goal_path"):
        w = json.load(open(f"eval/targets/reach/{target}.json"))["schemes"][name]["weights"]
        return lambda s: (w, 60)
    if name.startswith("fixed:"):
        spec_w, steps = name[6:].rsplit("@", 1)
        w = {kv.split("=")[0]: int(kv.split("=")[1]) for kv in spec_w.split(";")}
        return lambda s: (w, int(steps))
    if name.startswith("learned:"):
        f, steps = name[8:].rsplit("@", 1)
        w = json.load(open(f))["weights"]
        return lambda s: (w, int(steps))
    sys.exit(f"unknown arm {name}")


def main():
    cmd, spec, model, out = sys.argv[1:5]
    argv = sys.argv[5:]
    if cmd == "arms":
        n, seed0 = opt(argv, "--n", 4000), opt(argv, "--seed0", 30000)
        actions = spec_actions(spec, model)
        res = json.load(open(out)) if os.path.exists(out) else {}
        for name in opt(argv, "--arms", "d60,d300,s60").split(","):
            arm = arm_of(name, actions, opt(argv, "--target", ""))
            counts, total = measure(spec, model, arm, range(seed0, seed0 + n))
            res[name] = {"walks": n, "steps": total, "counts": counts}
            json.dump(res, open(out, "w"), indent=1, sort_keys=True)
            print(name, "done", flush=True)
    elif cmd == "learn":
        k, budget, cap = opt(argv, "--k", 0), opt(argv, "--budget", 2000), opt(argv, "--cap", 16)
        base = opt(argv, "--seed-base", 20000)
        w, hist = learn(spec, model, k, budget=budget, cap=cap, seed_base=base)
        json.dump({"k": k, "budget": budget, "cap": cap, "seed_base": base, "weights": w,
                   "history": hist}, open(out, "w"), indent=1, sort_keys=True)
        print(w)
    elif cmd == "search":
        k, budget, base = opt(argv, "--k", 0), opt(argv, "--budget", 2000), opt(argv, "--seed-base", 38000)
        w = search(spec, model, k, budget=budget, seed_base=base)
        json.dump({"k": k, "budget": budget, "seed_base": base, "weights": w}, open(out, "w"),
                  indent=1, sort_keys=True)
        print(w)


if __name__ == "__main__":
    main()
