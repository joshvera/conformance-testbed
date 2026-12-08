#!/usr/bin/env python3
"""Step 5a's clauses (flaky-target DESIGN.md rev 6, section 8) from `eval5a`'s output.

    python3 -I scripts/eval5a.py OUT/eval5a-*.jsonl [--json]

(a)  R5_1 minus A0 final length, paired: 95% interval below 0.
(a') the same for A0k5, read only if (b) does not reject.
(b)  among originals whose failing run had a `lost_incr` firing (race0) and where exactly
     one of A0 and R5_1 drifted, R5_1 is the one less often: one-sided exact sign test at
     5%. Fewer than 15 discordant originals at 400 extends the run to 800, once; the
     clauses are then read on all 800.
Undetermined finals are reported and count as not drifted.
"""
import json
import math
import sys


def t_quantile_975(df):
    # Normal approximation with a small-sample correction (Cornish-Fisher, two terms).
    z = 1.959964
    return z + (z ** 3 + z) / (4 * df) + (5 * z ** 5 + 16 * z ** 3 + 3 * z) / (96 * df ** 2)


def paired(xs):
    n = len(xs)
    m = sum(xs) / n
    sd = math.sqrt(sum((x - m) ** 2 for x in xs) / (n - 1))
    h = t_quantile_975(n - 1) * sd / math.sqrt(n)
    return m, m - h, m + h, sd


def sign_test_one_sided(k_fewer, n):
    """P(X >= k_fewer) for X ~ Binomial(n, 1/2): R5_1 drifted less in k_fewer of n."""
    return sum(math.comb(n, i) for i in range(k_fewer, n + 1)) / 2 ** n


def main():
    paths = [a for a in sys.argv[1:] if not a.startswith("--")]
    recs = [json.loads(l) for p in paths for l in open(p) if l.strip()]
    arms = [a for a in ("A0", "A0k5", "R5_1", "A1nb") if a in recs[0]]
    out = {"originals": len(recs), "race0": sum(r["race0"] for r in recs)}
    for a in arms:
        lens = [r[a]["len"] for r in recs]
        runs = [r[a]["runs"] for r in recs]
        classes = {}
        for r in recs:
            c = r[a]["class"]["class"]
            classes[c] = classes.get(c, 0) + 1
        held = [r for r in recs if r["race0"]]
        drift = sum(r[a]["class"]["class"] == "drifted" for r in held)
        out[a] = {
            "mean_len": round(sum(lens) / len(lens), 3),
            "mean_runs": round(sum(runs) / len(runs), 1),
            "classes": classes,
            "drift_of_race0": f"{drift}/{len(held)}",
            "drift_pct": round(100 * drift / max(len(held), 1), 2),
        }
    out["len0_mean"] = round(sum(r["len0"] for r in recs) / len(recs), 3)
    for name, a in (("a", "R5_1"), ("a_prime", "A0k5")):
        if a in arms:
            m, lo, hi, sd = paired([r[a]["len"] - r["A0"]["len"] for r in recs])
            out[name] = {
                "diff": f"{a} - A0",
                "mean": round(m, 3),
                "ci95": [round(lo, 3), round(hi, 3)],
                "sd": round(sd, 2),
                "pass": hi < 0,
            }
    held = [r for r in recs if r["race0"]]
    d = lambda r, a: r[a]["class"]["class"] == "drifted"
    only_a0 = sum(d(r, "A0") and not d(r, "R5_1") for r in held)
    only_r5 = sum(d(r, "R5_1") and not d(r, "A0") for r in held)
    n = only_a0 + only_r5
    p = sign_test_one_sided(only_a0, n) if n else 1.0
    out["b"] = {
        "discordant": n,
        "only_A0_drifted": only_a0,
        "only_R5_1_drifted": only_r5,
        "p_one_sided": round(p, 4),
        "reject": n > 0 and p < 0.05,
        "extend_to_800": n < 15,
    }
    a_ok = out.get("a", {}).get("pass", False)
    b_ok = out["b"]["reject"]
    ap_ok = out.get("a_prime", {}).get("pass", False)
    if a_ok and b_ok:
        outcome = "(a) and (b) pass: adopt R5_1 for lane runs (5b may run, but gate 2 failed on bank)"
    elif a_ok and ap_ok:
        outcome = "(a) passes, (b) does not reject, (a') passes: adopt A0k5; skip 5b"
    elif a_ok:
        outcome = "(a) passes, (b) does not reject, (a') fails: adopt R5_1 on (a) alone; skip 5b"
    else:
        outcome = "(a) fails: adopt nothing; report with gate 2's data; skip 5b"
    if out["b"]["extend_to_800"] and len(recs) < 800:
        outcome += " [provisional: fewer than 15 discordant, so the rule extends to 800 originals once]"
    out["outcome"] = outcome
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
