#!/usr/bin/env python3
"""Learned walk weights: arms, the learner, and the gates of
"Learned walk weights target (design).md" (rev 6) on a spec, with Spock.

Each walk is two Spock calls with the same seed, steps and weights:
`spock check --cover guards,writes,conditions --walk-seed` (goals the walk reaches, each with
the prefix that first reaches it) and, for the learner only, `spock walk --json` (the actions
offered at each step and the one taken; needs `offered` in the walk JSON, spock branch
claude/project-thread-mco2rt). The two walks are the same walk (same engine and seed).

Usage (SPOCK_BIN=...):
  lw.py arms   SPEC MODEL OUT.json [--n 4000] [--seed0 30000] [--arms d60,d300,s60,...]
  lw.py learn  SPEC MODEL OUT.json [--k 0] [--budget 2000] [--cap 16]
  lw.py search SPEC MODEL OUT.json [--k 0] [--budget 2000]
Arms: d60, d300, s60, inverse, iterated (from eval/targets/reach/T.json), fixed:NAME=W;NAME=W@L,
learned:FILE@L (a weight file written by `learn` or `search`).
Seeds (design section 2): calibration for learner seed k is 20000 + 2000k ..; random search
38000 + 2000k ..; measurement 30000 .. 33999.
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


def run(args):
    out = subprocess.run([SPOCK, *args], capture_output=True)
    return json.loads(out.stdout)


def weight_args(flag, weights):
    a = []
    for name, w in sorted(weights.items()):
        a += [flag, f"{name}={w}"]
    return a


def goals(spec, model, seed, steps, weights):
    """{goal id: first trace index} for every family goal the walk reaches, and action goals."""
    c = run(["check", "--json", "--model", model, "--cover", FAMILIES, "--walk-seed", str(seed),
             "--walk-steps", str(steps), *weight_args("--walk-weight", weights), spec])["coverage"]
    first = {}
    for fam in ("guards", "writes", "conditions"):
        for g in c.get(fam) or []:
            for row in g.get("rows") or [g]:
                if row.get("status") == "reached":
                    first[row["id"]] = len(row.get("trace") or g.get("trace") or [None]) - 1
    for a in c.get("actions") or []:
        first.setdefault("action:" + a["action"], len(a.get("trace") or [None]) - 1)
    return first


def offered_taken(spec, model, seed, steps, weights):
    w = run(["walk", "--json", "--model", model, "--seed", str(seed), "--steps", str(steps),
             *weight_args("--weight", weights), spec])
    taken = [s["action"] for s in w["trace"][1:]]
    return list(zip(w["offered"], taken))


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
    c = run(["check", "--json", "--model", model, "--cover", "actions", spec])["coverage"]
    return [a["action"] for a in c["actions"]] + list(c.get("unreachable") or [])


def measure(spec, model, arm, seeds):
    """arm(seed) -> (weights, steps). Returns per-goal hit counts and total steps."""
    def one(seed):
        w, steps = arm(seed)
        return goals(spec, model, seed, steps, w), steps
    counts, total = {}, 0
    with ThreadPoolExecutor(JOBS) as ex:
        for first, steps in ex.map(one, seeds):
            total += steps
            for g in first:
                counts[g] = counts.get(g, 0) + 1
    return counts, total


def luce_fit(steps, actions, cap, iters=50, prior=2.0):
    """Luce choice model by maximum a posteriori (Hunter 2004 MM): P(a | O) = w_a / sum_O w_b.
    Spock picks an action among those with a move, then a move, so n_a = 1.
    Prior: `prior` virtual steps that offer every action and take each 1/|A| of the time.
    It shrinks toward equal weights, and it keeps an action that is rarely offered (shipper's
    `tick` moves only in the goal state) from being fitted on a pseudo-count alone: a flat
    pseudo-count of taken with no offers drives such an action's weight to the cap."""
    w = {a: 1.0 for a in actions}
    t = {a: prior / len(actions) for a in actions}
    for _, a in steps:
        t[a] += 1
    for _ in range(iters):
        d = {a: 1e-9 + prior / sum(w.values()) for a in actions}
        for offered, _ in steps:
            tot = sum(w[b] for b in offered)
            for b in offered:
                d[b] += 1 / tot
        w = {a: t[a] / d[a] for a in actions}
        mx = max(w.values())
        w = {a: max(1 / cap, v / mx) for a, v in w.items()}
    mn = min(w.values())
    return {a: v / mn for a, v in w.items()}


def score_batch(batch):
    n = {}
    for first, _ in batch:
        for g in first:
            n[g] = n.get(g, 0) + 1
    return n, [sum(1 / n[g] for g in first) for first, _ in batch]


def learn(spec, model, k, budget=2000, batch=200, elite=0.1, sig=0.7, cap=16, steps=60):
    actions = spec_actions(spec, model)
    rng = random.Random(1000 + k)
    w = {a: 1.0 for a in actions}
    seed = 20000 + 2000 * k
    history = []
    for rnd in range(budget // batch):
        jit = [{a: min(cap, max(1, w[a] * 2 ** rng.gauss(0, sig))) for a in actions}
               for _ in range(batch)]
        ints = [{a: max(1, round(v)) for a, v in j.items()} for j in jit]
        seeds = list(range(seed, seed + batch))
        seed += batch

        def one(i):
            first = goals(spec, model, seeds[i], steps, ints[i])
            return first, offered_taken(spec, model, seeds[i], steps, ints[i])
        with ThreadPoolExecutor(JOBS) as ex:
            walks = list(ex.map(one, range(batch)))
        n, sc = score_batch([(f, None) for f, _ in walks])
        idx = sorted(range(batch), key=lambda i: -sc[i])[: int(batch * elite)]
        elite_steps = []
        for i in idx:
            first, ot = walks[i]
            if not first:
                continue
            g = min(first, key=lambda g: (n[g], first[g]))
            elite_steps += ot[: first[g]]
        if elite_steps:
            new = luce_fit(elite_steps, actions, cap)
            w = {a: 2 ** (0.7 * math.log2(new[a]) + 0.3 * math.log2(w[a])) for a in actions}
            mn = min(w.values())
            w = {a: min(cap, v / mn) for a, v in w.items()}
        history.append({a: round(v, 2) for a, v in w.items()})
    return {a: max(1, round(v)) for a, v in w.items()}, history


def search(spec, model, k, budget=2000, per=20, steps=60):
    """Random search: budget/per random vectors (log-uniform [1, 16], rounded), each walked
    `per` times, best by the learner's rarity-weighted score summed over its walks."""
    actions = spec_actions(spec, model)
    rng = random.Random(5000 + k)
    seed0 = 38000 + 2000 * k
    cands = [{a: max(1, round(16 ** rng.random())) for a in actions} for _ in range(budget // per)]

    def one(i):
        return [goals(spec, model, seed0 + i * per + j, steps, cands[i]) for j in range(per)]
    with ThreadPoolExecutor(JOBS) as ex:
        res = list(ex.map(one, range(len(cands))))
    n = {}
    for fs in res:
        for f in fs:
            for g in f:
                n[g] = n.get(g, 0) + 1
    best = max(range(len(cands)), key=lambda i: sum(1 / n[g] for f in res[i] for g in f))
    return cands[best]


def opt(argv, name, default):
    return type(default)(argv[argv.index(name) + 1]) if name in argv else default


def main():
    cmd, spec, model, out = sys.argv[1:5]
    argv = sys.argv[5:]
    if cmd == "arms":
        n, seed0 = opt(argv, "--n", 4000), opt(argv, "--seed0", 30000)
        names = opt(argv, "--arms", "d60,d300,s60").split(",")
        target = opt(argv, "--target", "")
        actions = spec_actions(spec, model)
        res = json.load(open(out)) if os.path.exists(out) else {}
        for name in names:
            if name == "d60":
                arm = lambda s: ({}, 60)
            elif name == "d300":
                arm = lambda s: ({}, 300)
            elif name == "s60":
                arm = lambda s: swarm(actions, s)
            elif name in ("inverse", "iterated", "goal_path"):
                w = json.load(open(f"eval/targets/reach/{target}.json"))["schemes"][name]["weights"]
                arm = (lambda w: lambda s: (w, 60))(w)
            elif name.startswith("fixed:"):
                spec_w, steps = name[6:].rsplit("@", 1)
                w = {kv.split("=")[0]: int(kv.split("=")[1]) for kv in spec_w.split(";")}
                arm = (lambda w, L: lambda s: (w, L))(w, int(steps))
            elif name.startswith("learned:"):
                f, steps = name[8:].rsplit("@", 1)
                w = json.load(open(f))["weights"]
                arm = (lambda w, L: lambda s: (w, L))(w, int(steps))
            else:
                sys.exit(f"unknown arm {name}")
            counts, total = measure(spec, model, arm, range(seed0, seed0 + n))
            res[name] = {"walks": n, "steps": total, "counts": counts}
            json.dump(res, open(out, "w"), indent=1, sort_keys=True)
            print(name, "done", flush=True)
    elif cmd == "learn":
        k, budget, cap = opt(argv, "--k", 0), opt(argv, "--budget", 2000), opt(argv, "--cap", 16)
        w, hist = learn(spec, model, k, budget=budget, cap=cap)
        json.dump({"k": k, "budget": budget, "cap": cap, "weights": w, "history": hist},
                  open(out, "w"), indent=1, sort_keys=True)
        print(w)
    elif cmd == "search":
        k, budget = opt(argv, "--k", 0), opt(argv, "--budget", 2000)
        w = search(spec, model, k, budget=budget)
        json.dump({"k": k, "budget": budget, "weights": w}, open(out, "w"), indent=1, sort_keys=True)
        print(w)


if __name__ == "__main__":
    main()
