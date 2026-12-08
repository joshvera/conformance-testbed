#!/usr/bin/env python3
"""Section 6 of "Learned walk weights target (design).md" (rev 6): no-regress of learned
weights (L60) against each target's W60 on the existing targets.

  s6.py run TARGET OUT.json [--n 4000] [--raft-root DIR]
      W60 sample A (seeds 34000 ..) and sample B (30000 ..), 5 learner seeds (calibration
      20000 + 2000k, 2,000 walks each) and their L60 on 30000 ..; for kvs, abp and inbox also
      inverse on 30000 ... Writes per-arm goal counts and, per walk set, the walks reaching
      any goal of the target's below-floor set (fixed by sample A).
  s6.py report DIR...   applies the units and the decision to every OUT.json in DIR.

Multi-Paxos is sampled at 1,000 walks per arm (`--n 1000`) and reported, not decided.
Units (one-sided, z = 1.645), classified by sample A, tested as sample B against each L60:
common (A >= 10% of walks): Newcombe-Wilson lower bound of L60 - W60 > -5 points; rare with
data (1.5% <= A < 10%): Katz lower bound of L60/W60 > 0.5; below the floor (A > 0, < 1.5%):
one pooled unit, walks reaching any such goal, same ratio test, report-only if A < 1.5% of
walks. A unit fails if it fails for 3 or more of the 5 learner seeds.
"""
import importlib.util
import json
import math
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lw  # noqa: E402

ROOT = Path(__file__).resolve().parents[3]
Z = 1.645
SEEDS = 5
SAMPLE_B, SAMPLE_A, CALIBRATION = 30000, 34000, 20000
COMMON, FLOOR = 0.10, 0.015  # as fractions of the walks: 400 and 60 of 4,000
INVERSE_TARGETS = ("kvs", "abp", "inbox")
DECIDED_EXCEPT = ("multipaxos",)


def reach_module():
    spec = importlib.util.spec_from_file_location("reach", ROOT / "eval" / "reach.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def target_files(target, raft_root):
    spec, cover_model, walk_model = reach_module().TARGETS[target]
    spec = str(Path(raft_root) / spec[5:]) if spec.startswith("RAFT/") else str(ROOT / spec)
    for d in ("eval/reach", "eval/targets/reach"):
        if (ROOT / d / f"{target}.json").exists():
            return spec, walk_model, json.load(open(ROOT / d / f"{target}.json"))
    sys.exit(f"no reach table for {target}")


def reached_sets(spec, model, weights, steps, seed0, n):
    plans = [(s, steps, weights) for s in range(seed0, seed0 + n)]
    return [set(line["reached"]) for line in lw.walks(spec, model, plans)]


def counts_of(sets):
    c = {}
    for r in sets:
        for g in r:
            c[g] = c.get(g, 0) + 1
    return c


def labels(spec, model):
    """{goal id: readable label} from one full walk line (every goal is listed there)."""
    c = lw.walks(spec, model, [(SAMPLE_B, 60, {})], brief=False)[0]["coverage"]
    out = {a["id"]: f"action:{a['action']}" for a in c.get("actions") or []}
    for fam in ("guards", "writes", "conditions"):
        for g in c.get(fam) or []:
            for row in g.get("rows") or [g]:
                at = g.get("at") or {}
                what = row.get("with") or row.get("form") or row.get("case") or ""
                cond = (g.get("condition") or "")[:40]
                out[row["id"]] = f"{fam}:{g.get('action', '')}:L{at.get('line')}:{cond}:{what}"
    return out


def run(target, out, n, raft_root):
    spec, model, table = target_files(target, raft_root)
    w60 = table["schemes"][table["w60"]]
    arms = {"w60_a": reached_sets(spec, model, w60["weights"], w60["steps"], SAMPLE_A, n),
            "w60_b": reached_sets(spec, model, w60["weights"], w60["steps"], SAMPLE_B, n)}
    if target in INVERSE_TARGETS:
        inv = table["schemes"]["inverse"]
        arms["inverse"] = reached_sets(spec, model, inv["weights"], inv["steps"], SAMPLE_B, n)
    vectors = []
    for k in range(SEEDS):
        w, _ = lw.learn(spec, model, k, seed_base=CALIBRATION)
        vectors.append(w)
        arms[f"l60_{k}"] = reached_sets(spec, model, w, 60, SAMPLE_B, n)
    a = counts_of(arms["w60_a"])
    below = sorted(g for g, h in a.items() if h < FLOOR * n)
    res = {"target": target, "spec": spec, "model": model, "walks": n, "w60": table["w60"],
           "w60_weights": w60["weights"], "learned": vectors, "below_floor": below,
           "labels": labels(spec, model),
           "counts": {name: counts_of(s) for name, s in arms.items()},
           "pooled": {name: sum(1 for r in s if r & set(below)) for name, s in arms.items()}}
    Path(out).parent.mkdir(parents=True, exist_ok=True)
    Path(out).write_text(json.dumps(res, indent=1, sort_keys=True) + "\n")


def wilson(h, n):
    p, d = h / n, 1 + Z * Z / n
    c = (p + Z * Z / (2 * n)) / d
    r = Z * math.sqrt(p * (1 - p) / n + Z * Z / (4 * n * n)) / d
    return c - r, c + r


def diff_lower(hl, hw, n):
    """Newcombe (method 10) lower bound of p_L - p_W."""
    (ll, _), (_, uw) = wilson(hl, n), wilson(hw, n)
    return hl / n - hw / n - math.sqrt((hl / n - ll) ** 2 + (uw - hw / n) ** 2)


def ratio_bounds(hl, hw, n, z=Z):
    """Katz log interval of p_L / p_W (0.5 added to a zero count)."""
    hl, hw = max(hl, 0.5), max(hw, 0.5)
    se = math.sqrt(1 / hl - 1 / n + 1 / hw - 1 / n)
    r = hl / hw
    return r * math.exp(-z * se), r * math.exp(z * se)


def units(res, arms):
    """[(unit, kind, A hits, B hits, [L hits per arm], [fails per arm])] for the given L arms."""
    n, c = res["walks"], res["counts"]
    a, b = c["w60_a"], c["w60_b"]
    out = []
    for g, ha in sorted(a.items()):
        hb = b.get(g, 0)
        ls = [c[x].get(g, 0) for x in arms]
        if ha >= COMMON * n:
            fails = [diff_lower(hl, hb, n) <= -0.05 for hl in ls]
            out.append((g, "common", ha, hb, ls, fails))
        elif ha >= FLOOR * n:
            fails = [ratio_bounds(hl, hb, n)[0] <= 0.5 for hl in ls]
            out.append((g, "rare", ha, hb, ls, fails))
    p = res["pooled"]
    if res["below_floor"]:
        ls = [p[x] for x in arms]
        kind = "pooled" if p["w60_a"] >= FLOOR * n else "pooled (report only)"
        fails = [kind == "pooled" and ratio_bounds(hl, p["w60_b"], n)[0] <= 0.5 for hl in ls]
        out.append((f"{len(res['below_floor'])} below-floor goals", kind, p["w60_a"], p["w60_b"], ls, fails))
    return out


def report(dirs):
    files = sorted(f for d in dirs for f in Path(d).glob("*.json"))
    failed_targets = []
    for f in files:
        res = json.load(open(f))
        t, n, lab = res["target"], res["walks"], res["labels"]
        larms = [f"l60_{k}" for k in range(SEEDS)]
        us = units(res, larms)
        allowance = [u for u in units(res, ["w60_a"]) if u[5][0]]
        bad = [u for u in us if sum(u[5]) >= 3]
        decided = t not in DECIDED_EXCEPT
        if bad and decided:
            failed_targets.append(t)
        print(f"\n## {t} ({n} walks per arm; W60 = {res['w60']}; "
              f"{'decided' if decided else 'sampled, reported only'})")
        print("learned:", "; ".join(" ".join(f"{a.split('::')[-1]}={v}" for a, v in w.items())
                                    for w in res["learned"]))
        kinds = {}
        for u in us:
            kinds[u[1]] = kinds.get(u[1], 0) + 1
        print("units:", kinds, "| failed:", len(bad), "| allowance (A vs B) failures:", len(allowance))
        for u in bad + allowance:
            print(f"  FAIL {lab.get(u[0], u[0])} [{u[1]}] A {u[2]} B {u[3]} L60 {u[4]}")
        worst = sorted(us, key=lambda u: sorted(u[4])[2] / max(u[3], 1))[:3]
        for u in worst:
            print(f"  lowest {lab.get(u[0], u[0])} [{u[1]}] B {u[3]} L60 {u[4]}")
        gains = sorted(((g, h) for g, h in res["counts"]["l60_0"].items()
                        if g not in res["counts"]["w60_a"]), key=lambda x: -x[1])[:3]
        if gains:
            print("  new under L60 seed 0:", ", ".join(f"{lab.get(g, g)} {h}" for g, h in gains))
        if "inverse" in res["counts"]:
            b, inv = res["counts"]["w60_b"], res["counts"]["inverse"]
            g = max(b, key=lambda g: b[g] - inv.get(g, 0))
            ls = [res["counts"][x].get(g, 0) for x in larms]
            print(f"  inverse's worst goal {lab.get(g, g)}: W60 {b[g]} inverse {inv.get(g, 0)} L60 {ls}")
    print("\nDECISION:", "no unit fails on a decided target" if not failed_targets
          else f"units fail on {', '.join(failed_targets)}")


def main():
    if sys.argv[1] == "run":
        argv = sys.argv[4:]
        raft = lw.opt(argv, "--raft-root", str(ROOT.parent / "raft-vote-testbed"))
        run(sys.argv[2], sys.argv[3], lw.opt(argv, "--n", 4000), raft)
    elif sys.argv[1] == "report":
        report(sys.argv[2:])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
