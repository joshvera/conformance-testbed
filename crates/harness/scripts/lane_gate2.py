#!/usr/bin/env python3
"""Gate 2's statistics (flaky-target DESIGN.md rev 6, section 7) from `gate2`'s output.

    python3 -I crates/harness/scripts/lane_gate2.py OUT_DIR/gate2.json [--json]

`OUT_DIR/gate2.json` is what `harness::lane_gate::gate2` writes (or, for the first `bank`
run, `bank`'s earlier `gate2` binary, whose deletion record names `outcome` instead of
`failing`).

Independence: lag-1 autocorrelation of each program's 1-worker hit sequence, centered on
that program's own rate, averaged with weights p(1 - p); pass within +-0.05.
Load: the pooled 4-worker rate within 5 points of the pooled 1-worker rate, and a
heterogeneity test over programs at 1% (sum over programs of the squared z of each
program's 4-worker minus 1-worker rate, against chi-square with one degree of freedom per
program; the design names the test but not its form, this is the reading used).
Deletion stability: per program, the ratio of the rate after deletion to before, with a
95% interval (Katz log method; a zero count gets 0.5 added to both counts); pass if no
more than 1 program (of 15; of 10 with no high-rate programs) has an interval wholly
outside [0.5, 2].
"""
import json
import math
import sys


def chi2_sf(x, k):
    """Survival function of chi-square with k degrees of freedom (series for the lower
    regularized gamma)."""
    if x <= 0:
        return 1.0
    a, t = k / 2.0, x / 2.0
    term = total = 1.0 / a
    n = 1
    while term > total * 1e-15 and n < 10000:
        term *= t / (a + n)
        total += term
        n += 1
    lower = total * math.exp(-t + a * math.log(t) - math.lgamma(a))
    return max(0.0, 1.0 - lower)


def lag1(hits):
    n = len(hits)
    p = sum(hits) / n
    if p in (0.0, 1.0):
        return None, p
    c = [h - p for h in hits]
    num = sum(c[i] * c[i + 1] for i in range(n - 1))
    den = sum(x * x for x in c)
    return num / den, p


def ratio_ci(h1, n1, h0, n0):
    if h1 == 0 or h0 == 0:
        h1, h0 = h1 + 0.5, h0 + 0.5
    r = (h1 / n1) / (h0 / n0)
    se = math.sqrt(1 / h1 - 1 / n1 + 1 / h0 - 1 / n0)
    return r, r * math.exp(-1.96 * se), r * math.exp(1.96 * se)


def failing_line(d):
    if "outcome" in d:
        return f"{d['outcome'].get('log')}:{d['outcome'].get('line')}"
    return ",".join(f"l{x['lane'] + 1}:{x['line']}" for x in d.get("failing", [])) or "barrier"


def main():
    data = json.load(open(sys.argv[1]))
    progs = data["programs"]
    rows = []
    wsum = rsum = 0.0
    chi = 0.0
    dof = 0
    tot1 = tot4 = n1 = n4 = 0
    outside = 0
    for p in progs:
        one = [c == "1" for c in p["one"]]
        four = [c == "1" for c in p["four"]]
        r, rate1 = lag1(one)
        rate4 = sum(four) / len(four)
        if r is not None:
            w = rate1 * (1 - rate1)
            wsum += w
            rsum += w * r
        tot1 += sum(one)
        n1 += len(one)
        tot4 += sum(four)
        n4 += len(four)
        pool = (sum(one) + sum(four)) / (len(one) + len(four))
        var = pool * (1 - pool) * (1 / len(one) + 1 / len(four))
        if var > 0:
            chi += (rate4 - rate1) ** 2 / var
            dof += 1
        row = {
            "walk": p["walk"],
            "bin": p["bin"],
            "rate_1": round(rate1, 4),
            "rate_4": round(rate4, 4),
            "lag1": None if r is None else round(r, 4),
        }
        if p.get("deleted"):
            d = [c == "1" for c in p["deleted"]]
            rr, lo, hi = ratio_ci(sum(d), len(d), sum(one), len(one))
            out = hi < 0.5 or lo > 2
            outside += out
            del_ = p["deletion"]["deleted"]
            row.update(
                rate_deleted=round(sum(d) / len(d), 4),
                ratio=round(rr, 3),
                ratio_ci=[round(lo, 3), round(hi, 3)],
                ratio_outside=out,
                deleted=f"l{del_['lane'] + 1}[{del_['index']}]",
                failing_line=failing_line(p["deletion"]),
            )
        else:
            row.update(deleted=None, note=p["deletion"].get("note", "no taken input precedes x"))
        rows.append(row)
    ac = rsum / wsum if wsum else float("nan")
    p_het = chi2_sf(chi, dof) if dof else float("nan")
    high = sum(1 for p in progs if p["bin"] == "high")
    allowed = 1
    deletions = sum(1 for r in rows if r.get("deleted"))
    summary = {
        "programs": len(progs),
        "high_rate_programs": high,
        "autocorrelation": round(ac, 4),
        "autocorrelation_pass": abs(ac) <= 0.05,
        "rate_1_pooled": round(tot1 / n1, 4),
        "rate_4_pooled": round(tot4 / n4, 4),
        "load_shift_points": round(100 * (tot4 / n4 - tot1 / n1), 2),
        "load_shift_pass": abs(tot4 / n4 - tot1 / n1) <= 0.05,
        "heterogeneity_chi2": round(chi, 2),
        "heterogeneity_dof": dof,
        "heterogeneity_p": round(p_het, 4),
        "heterogeneity_pass": p_het >= 0.01,
        "deletions": deletions,
        "deletion_outside": outside,
        "deletion_pass": outside <= allowed,
    }
    summary["gate2_pass"] = all(
        summary[k]
        for k in ["autocorrelation_pass", "load_shift_pass", "heterogeneity_pass", "deletion_pass"]
    )
    if "--json" in sys.argv:
        print(json.dumps({"summary": summary, "programs": rows}, indent=2))
        return
    print("| walk | bin | rate 1w | rate 4w | lag-1 | deleted | rate after | ratio (95% CI) |")
    print("|---|---|---|---|---|---|---|---|")
    for r in rows:
        ci = r.get("ratio_ci")
        print(
            f"| {r['walk']} | {r['bin']} | {r['rate_1']:.3f} | {r['rate_4']:.3f} | {r['lag1']} | "
            f"{r.get('deleted')} | {r.get('rate_deleted', '-')} | "
            + (f"{r['ratio']} ({ci[0]}-{ci[1]}){' **out**' if r['ratio_outside'] else ''}" if ci else "-")
            + " |"
        )
    print()
    for k, v in summary.items():
        print(f"- {k}: {v}")


if __name__ == "__main__":
    main()
