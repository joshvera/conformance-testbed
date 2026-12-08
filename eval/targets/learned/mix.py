#!/usr/bin/env python3
"""Mixed walk budgets: part of each target's walks under learned weights (L60), the rest
under its W60 scheme. Pre-registration: eval/targets/learned/mix/PREREG.md (read it first;
seeds, arms and bars are fixed there).

  mix.py run TARGET OUT.json [--n 4000] [--raft-root DIR]
  mix.py report DIR... --targets T1,T2,... [--commit SHA]
      prints DECISION only if every decided target in --targets is present at N_REG walks.

Per target and learner seed k (k = 0..4), on seeds no earlier run used:
  W60 sample A 330000.., sample B 334000..; L_k learned on calibration 300000 + 2000k;
  MIX10 seeds 340000 + 4000k + i: walk i under L_k if i < 0.1 n, else W60;
  MIXA  seeds 360000 + 4000k + i: walk i under L_k if i < p_k n, else W60, where p_k comes
        from estimation walks (W60 310000.., L_k 320000 + 2000k..; M walks each; adaptive_p);
  L60 (report only) seeds 380000 + 4000k ...
The units and their tests are section 6's (s6.units): classified by sample A, sample B
against each arm's 5 seeds, a unit fails if it fails for 3 or more seeds.
"""
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lw  # noqa: E402
import s6  # noqa: E402

SEEDS = s6.SEEDS
SAMPLE_A, SAMPLE_B = 330000, 334000
CALIBRATION = 300000
EST_W60, EST_L = 310000, 320000
ARM_SEED0 = {"mix10": 340000, "mixa": 360000, "l60": 380000}
DECIDED_ARMS = ("mix10", "mixa")
P_FIXED = 0.10
M = 2000            # ratio-estimation walks per arm
N_REG = 4000        # registered walks per arm (decided targets)
C_NOISE = 3.29      # half-widths of the comparison's noise kept out of each goal's budget
MIN_BUDGET = 0.25   # points
RATIO_SPEND = 0.25  # the most a rare goal's mix ratio may fall in expectation
P_CAP = 0.5
STRIDE = 4000       # arm seeds per learner seed
GAIN_GM = 1.10
SATURATED = 3800    # a gain unit with this many sample-A hits cannot gain
PAIRS = {"admit_deep": "admit", "ebr_deep": "ebr", "locks_deep": "locks", "paxos1": "paxos"}
SPOCK_REF = "defca4653ed94b76575f75b8236742c78979ee06"


def adaptive_p(w, l, m, n=N_REG):
    """MIXA's fraction of walks under L_k, from m estimation walks per arm (w, l: hits).

    Points rule, every goal W60 reaches: the drop's one-sided 95% upper bound,
    up_g = 100 (pw - pl + z se), may cost at most budget_g points at fraction p, where
    budget_g = max(MIN_BUDGET, 5 - 100 C_NOISE sqrt((pw(1-pw) + pm(1-pm)) / n)),
    pm = max(pw - 0.03, 0): the 5-point bar less the comparison's noise at the goal's rate.
    Ratio rule, goals with 30 to 199 W60 hits: r_lo, the Katz lower bound of L/W60, caps
    p at RATIO_SPEND / (1 - r_lo). p = min(P_CAP, every cap). Returns (p, binding goal, cap)."""
    p, why = P_CAP, None
    for g in sorted(w):
        hw = w[g]
        pw, pl = hw / m, l.get(g, 0) / m
        se = math.sqrt((pw * (1 - pw) + pl * (1 - pl)) / m)
        up = 100 * (pw - pl + s6.Z * se)
        pm = max(pw - 0.03, 0.0)
        budget = max(MIN_BUDGET, 5 - 100 * C_NOISE * math.sqrt((pw * (1 - pw) + pm * (1 - pm)) / n))
        if up > 0 and budget / up < p:
            p, why = budget / up, (g, "points")
        if 30 <= hw < 200:
            r_lo = s6.ratio_bounds(l.get(g, 0), hw, m)[0]
            if r_lo < 1 and RATIO_SPEND / (1 - r_lo) < p:
                p, why = RATIO_SPEND / (1 - r_lo), (g, "ratio")
    return p, why


def mixed_sets(spec, model, learned, w60, seed0, n, p):
    n_l = round(p * n)
    plans = [(seed0 + i, 60 if i < n_l else w60["steps"], learned if i < n_l else w60["weights"])
             for i in range(n)]
    return [set(line["reached"]) for line in lw.walks(spec, model, plans)]


def run(target, out, n, raft_root):
    spec, model, table = s6.target_files(target, raft_root)
    w60 = table["schemes"][table["w60"]]
    arms = {"w60_a": s6.reached_sets(spec, model, w60["weights"], w60["steps"], SAMPLE_A, n),
            "w60_b": s6.reached_sets(spec, model, w60["weights"], w60["steps"], SAMPLE_B, n)}
    est_w = s6.reached_sets(spec, model, w60["weights"], w60["steps"], EST_W60, M)
    vectors, ps = [], []
    for k in range(SEEDS):
        w, _ = lw.learn(spec, model, k, seed_base=CALIBRATION)
        vectors.append(w)
        est_l = s6.reached_sets(spec, model, w, 60, EST_L + 2000 * k, M)
        p, why = adaptive_p(s6.counts_of(est_w), s6.counts_of(est_l), M)
        ps.append({"p": p, "binding": why})
        arms[f"mix10_{k}"] = mixed_sets(spec, model, w, w60, ARM_SEED0["mix10"] + STRIDE * k, n, P_FIXED)
        arms[f"mixa_{k}"] = mixed_sets(spec, model, w, w60, ARM_SEED0["mixa"] + STRIDE * k, n, p)
        arms[f"l60_{k}"] = s6.reached_sets(spec, model, w, 60, ARM_SEED0["l60"] + STRIDE * k, n)
    a = s6.counts_of(arms["w60_a"])
    below = sorted(g for g, h in a.items() if h < s6.FLOOR * n)
    res = {"spock_ref": SPOCK_REF, "seeds": {"sample_a": SAMPLE_A, "sample_b": SAMPLE_B,
           "calibration": CALIBRATION, "est_w60": EST_W60, "est_l": EST_L, **ARM_SEED0},
           "target": target, "spec": spec, "model": model, "walks": n, "w60": table["w60"],
           "w60_weights": w60["weights"], "learned": vectors, "mixa_p": ps, "below_floor": below,
           "labels": s6.labels(spec, model),
           "counts": {name: s6.counts_of(s) for name, s in arms.items()},
           "pooled": {name: sum(1 for r in s if r & set(below)) for name, s in arms.items()}}
    Path(out).parent.mkdir(parents=True, exist_ok=True)
    Path(out).write_text(json.dumps(res, indent=1, sort_keys=True) + "\n")


def gain_unit(res):
    """The target's weakest unit with data: its pooled below-floor unit if sample A has >= 1.5%
    of walks there, else its goal with the fewest sample A hits among those with >= 1.5%."""
    n, a = res["walks"], res["counts"]["w60_a"]
    if res["below_floor"] and res["pooled"]["w60_a"] >= s6.FLOOR * n:
        return "pooled", lambda arm: res["pooled"][arm]
    goals = [g for g, h in a.items() if h >= s6.FLOOR * n]
    if not goals:
        return None, None
    g = min(goals, key=lambda g: (a[g], g))
    return g, lambda arm: res["counts"][arm].get(g, 0)


def assess(res, arm):
    """(failed units, gain) of one arm on one target; gain is (median-seed ratio to sample B,
    its Katz lower bound, sample A hits) on the target's gain unit, or None."""
    n = res["walks"]
    names = [f"{arm}_{k}" for k in range(SEEDS)]
    bad = [u for u in s6.units(res, names) if sum(u[5]) >= 3]
    g, hits = gain_unit(res)
    if g is None:
        return bad, None
    b = hits("w60_b")
    med = sorted(hits(x) for x in names)[SEEDS // 2]
    return bad, (med / max(b, 1), s6.ratio_bounds(med, b, n)[0], hits("w60_a"))


def verdict(failed, gains):
    """failed: decided targets with a failed unit; gains: [(ratio, lower bound, A hits)] over
    decided targets with a gain unit. The arm enters the menu if no unit fails and the gain
    bar holds: geometric mean ratio >= GAIN_GM over all of them, and the lower bound above 1
    on at least half of those whose gain unit has fewer than SATURATED sample-A hits."""
    gm = math.exp(sum(math.log(max(r, 1e-9)) for r, _, _ in gains) / len(gains)) if gains else float("nan")
    open_ = [lo for _, lo, a in gains if a < SATURATED]
    sig = sum(1 for lo in open_ if lo > 1)
    useful = gm >= GAIN_GM and 2 * sig >= len(open_)
    return {"no_regress": not failed, "failed": failed, "gain_gm": gm, "gain_sig": sig,
            "gain_targets": len(gains), "gain_open": len(open_), "useful": useful,
            "enters": not failed and useful}


def report(dirs, commit="unknown", expected=()):
    files = sorted(f for d in dirs for f in Path(d).glob("*.json"))
    print(f"conformance-testbed {commit}")
    complete = set()
    failed = {arm: [] for arm in DECIDED_ARMS}
    gains = {arm: [] for arm in DECIDED_ARMS}
    pairs = {arm: {} for arm in DECIDED_ARMS}
    for f in files:
        res = json.load(open(f))
        t, n, lab = res["target"], res["walks"], res["labels"]
        decided = t not in s6.DECIDED_EXCEPT
        if decided and n == N_REG and res.get("spock_ref") == SPOCK_REF:
            complete.add(t)
        print(f"\n## {t} ({n} walks per arm; W60 = {res['w60']}; "
              f"{'decided' if decided else 'sampled, reported only'})")
        print("MIXA p per seed:", ", ".join(
            f"{x['p']:.3f} ({x['binding'][1] + ' ' + lab.get(x['binding'][0], x['binding'][0])[:40] if x['binding'] else 'cap'})"
            for x in res["mixa_p"]))
        allowance = [u for u in s6.units(res, ["w60_a"]) if u[5][0]]
        print("allowance (A vs B) failures:", len(allowance))
        g, hits = gain_unit(res)
        if g is not None:
            print(f"gain unit {lab.get(g, g)[:70]}: A {hits('w60_a')} B {hits('w60_b')}")
        for arm in DECIDED_ARMS + ("l60",):
            bad, gain = assess(res, arm)
            if arm in DECIDED_ARMS and decided:
                if bad:
                    failed[arm].append(t)
                if gain is not None:
                    gains[arm].append(gain)
                    pairs[arm].setdefault(PAIRS.get(t, t), []).append(math.log(max(gain[0], 1e-9)))
            c = res["counts"]
            new = sum(1 for g in set().union(*(c[f"{arm}_{k}"] for k in range(SEEDS)))
                      if g not in c["w60_a"] and g not in c["w60_b"]
                      and sum(1 for k in range(SEEDS) if g in c[f"{arm}_{k}"]) >= 3)
            line = f"  {arm}: failed units {len(bad)}, new goals (>= 3 seeds, in neither A nor B) {new}"
            if gain is not None:
                ls = [hits(f"{arm}_{k}") for k in range(SEEDS)]
                line += f" | gain unit {ls} ratio {gain[0]:.2f} (lower {gain[1]:.2f})"
            print(line)
            for u in bad:
                print(f"    FAIL {lab.get(u[0], u[0])} [{u[1]}] A {u[2]} B {u[3]} {arm} {u[4]}")
        for u in allowance:
            print(f"  allowance FAIL {lab.get(u[0], u[0])} [{u[1]}] A {u[2]} B {u[3]}")
    missing = sorted(set(expected) - complete)
    print()
    for arm in DECIDED_ARMS:
        v = verdict(failed[arm], gains[arm])
        print(f"{arm}: no-regress {'PASS' if v['no_regress'] else 'FAIL on ' + ', '.join(v['failed'])}; "
              f"gain: geometric mean {v['gain_gm']:.2f} over {v['gain_targets']} targets, "
              f"{v['gain_sig']} of {v['gain_open']} unsaturated with lower bound > 1 "
              f"-> {'PASS' if v['useful'] else 'FAIL'}")
        pg = [sum(v) / len(v) for v in pairs[arm].values()]
        print(f"  (descriptive) geometric mean with spec pairs collapsed: "
              f"{math.exp(sum(pg) / len(pg)) if pg else float('nan'):.2f} over {len(pg)}")
        if missing or not expected:
            print(f"  DECISION {arm}: incomplete (missing: {', '.join(missing) or 'no target list given'})")
        else:
            print(f"  DECISION {arm}: {'enters the menu' if v['enters'] else 'does not enter the menu'}")


def main():
    if sys.argv[1] == "run":
        argv = sys.argv[4:]
        raft = lw.opt(argv, "--raft-root", str(s6.ROOT.parent / "raft-vote-testbed"))
        run(sys.argv[2], sys.argv[3], lw.opt(argv, "--n", 4000), raft)
    elif sys.argv[1] == "report":
        argv = sys.argv[2:]
        commit = lw.opt(argv, "--commit", "unknown")
        expected = [t for t in lw.opt(argv, "--targets", "").split(",") if t and t not in s6.DECIDED_EXCEPT]
        dirs = [a for i, a in enumerate(argv) if not a.startswith("--") and (i == 0 or argv[i - 1] not in ("--commit", "--targets"))]
        report(dirs, commit, expected)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
