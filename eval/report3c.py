#!/usr/bin/env python3
"""Run 3c's report (eval/RULE.md v4): contested and eligible mutants, counted kills and the
shortlist (items 5 to 9), A (item 13), B (item 14), the verdict table (item 15) and C (item 16).

Reads, all under eval/:
  reach/P.json, measure/P{,-d300,-w60,-s60}.jsonl, measure/P-replay.jsonl, corpus/P.json,
  mutants/*.json, triage3c.json, lint/labels.json, and the runs:
  runs/P{arm}-base-seeds0-9/ID.jsonl     (stage 1: every viable mutant, every arm, base budget)
  runs/P{arm}-seeds0-49/ID.jsonl         (stage 3; Multi-Paxos seeds0-29: families and corpora
                                          replayed in d60, walks to the base budget plus the
                                          killers' extra walks)
P is a model pair (paxos and paxos1 are the target Paxos). Writes eval/report3c.md and
eval/report3c.json.

Usage: python3 -I eval/report3c.py [--stage1 | --selftest] [--eval DIR (a copy of eval/, for tests)]
"""
import json
import math
import statistics
import sys
from pathlib import Path

EVAL = Path(__file__).resolve().parent

# Targets in the rule's draw order (item 14), each with its model pairs.
TARGETS = [
    ("paxos", ["paxos", "paxos1"]),
    ("two_phase", ["two_phase"]),
    ("raft", ["raft"]),
    ("multipaxos", ["multipaxos"]),
]
# The addendum (eval/RULE.md item 18, `--addendum`): new targets in admission order (the
# implementation-attempts table of eval/targets/candidates.md); hints_v3 counts for nothing.
ADDENDUM = False
ADD_TARGETS = [
    ("hints_v3", ["hints_v3"]),
    ("sweep", ["sweep"]),
    ("defrag", ["defrag"]),
    ("ckpt", ["ckpt"]),
    ("admit", ["admit"]),
    ("placement", ["placement"]),
]
HINTS = {"hints_v3"}
SUFFICIENCY_ONLY = False
B18_FAMILIES = ["actions", "guards", "writes"]
VERDICT_3C = {"actions": "stays, marked unproven", "guards": "stays, marked unproven", "writes": "moves"}
ARMS = ["d60", "d300", "w60"]
A_ARMS = ARMS + ["s60"]
SUFFIX = {"d60": "", "d300": "-d300", "w60": "-w60", "s60": "-s60"}
FAMILIES = ["actions", "guards", "writes", "conditions"]
BASE_SEEDS = list(range(10))
MAX_WALKS = 999
N = 20
GATE = 30
REPS = 2000
SPLITS = 200


def held_seeds(t):
    return list(range(10, 30 if t == "multipaxos" else 50))


def rerun_seeds(t):
    """Item 6: the 10 base seeds plus the rerun's, and the bar."""
    return (list(range(20)), 6) if t == "multipaxos" else (list(range(40)), 12)


def stage3_dir(p, arm):
    last = 29 if p == "multipaxos" else 49
    return EVAL / "runs" / f"{p}{SUFFIX[arm]}-seeds0-{last}"


def base_dir(p, arm):
    return EVAL / "runs" / f"{p}{SUFFIX[arm]}-base-seeds0-9"


# ---------------------------------------------------------------- random draws (item 14)


def fnv1a64(s):
    h = 0xCBF29CE484222325
    for b in s.encode():
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


class SplitMix64:
    def __init__(self, seed):
        self.s = seed & 0xFFFFFFFFFFFFFFFF

    def next_u64(self):
        m = 0xFFFFFFFFFFFFFFFF
        self.s = (self.s + 0x9E3779B97F4A7C15) & m
        z = self.s
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & m
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & m
        return z ^ (z >> 31)

    def draw(self):
        return (self.next_u64() >> 11) / float(1 << 53)

    def index(self, size):
        return int(self.draw() * size)


def nearest_rank(sorted_xs, pct):
    """The nearest-rank percentile (no interpolation)."""
    k = max(1, math.ceil(pct / 100 * len(sorted_xs)))
    return sorted_xs[k - 1]


# ---------------------------------------------------------------- delays


def or_col(vals):
    """Either model pair killing: True if any did, None if one can't say, else False."""
    vals = list(vals)
    if True in vals:
        return True
    return None if None in vals else False


def p_walks(kills):
    """Smoothed per-run kill probability from per-seed kills (item 14)."""
    return (sum(kills) + 0.5) / (len(kills) + 1)


def delay(p, n=N):
    return sum((1 - p) ** k for k in range(n))


# ---------------------------------------------------------------- inputs


def read_jsonl(path):
    if not path.exists():
        return []
    out = []
    for line in path.read_text().splitlines():
        try:
            out.append(json.loads(line))
        except json.JSONDecodeError:
            pass
    return out


def kills_outcome(r):
    return r.get("result", {}).get("outcome") in ("fail", "panic")


class Run:
    """One mutant's run in one arm, folded."""

    def __init__(self, records):
        self.records = records
        self.status = next((r["status"] for r in records if r.get("kind") == "end"), None)
        self.first_kill, self.walked, self.errors = {}, {}, set()
        self.killed_by, self.corpora, self.generated = set(), {}, {}
        self.killing_witnesses = {}
        for r in records:
            k = r.get("kind")
            if k == "walk":
                s, i = r["seed"], r["index"]
                self.walked[s] = max(self.walked.get(s, 0), i + 1)
                if r["result"]["outcome"] == "error":
                    self.errors.add(s)
                elif kills_outcome(r) and (s not in self.first_kill or i < self.first_kill[s]):
                    self.first_kill[s] = i
            elif k == "witness" and r["result"]["outcome"] != "pass":
                if r["result"]["outcome"] == "error":
                    continue
                for g in (r.get("group"), r.get("family")):
                    if g:
                        self.killed_by.add(g)
                        self.killing_witnesses.setdefault(g, []).append(r["id"])
            elif k == "corpus":
                self.corpora[r["name"]] = bool(r["killed"])
            elif k == "family":
                self.generated[r["family"]] = r.get("witnesses", 0) if "error" not in r else None

    def kill(self, seed, limit):
        """Whether seed `seed` killed within `limit` walks; None when the run can't say."""
        limit = min(limit, MAX_WALKS)
        if seed in self.errors:
            return None
        fk = self.first_kill.get(seed)
        if fk is not None:
            if fk < limit:
                return True
            return False
        if self.walked.get(seed, 0) >= limit:
            return False
        # Walked every walk it was given and found nothing: only a finished run says so.
        if self.status == "finished" and limit <= self.walk_limit():
            return False
        return None

    def walk_limit(self):
        return next((r.get("walk_limit", 0) for r in self.records if r.get("kind") == "done"), 0)


class Pair:
    """One model pair's frozen inputs: measures, budgets, corpora, reach."""

    def __init__(self, p):
        self.p = p
        self.reach = json.loads((EVAL / "reach" / f"{p}.json").read_text())
        self.measure = {a: read_jsonl(EVAL / "measure" / f"{p}{SUFFIX[a]}.jsonl") for a in A_ARMS}
        self.t_walk = {}
        for a in A_ARMS:
            secs = [r["seconds"] for r in self.measure[a] if r.get("kind") == "walk"]
            self.t_walk[a] = statistics.median(secs) if secs else None
        self.T = 10 * self.t_walk["d60"]
        corpus = EVAL / "corpus" / f"{p}.json"
        self.corpus = json.loads(corpus.read_text()) if corpus.exists() else {}
        same = self.corpus.get("identical_to_d60", {})
        # An arm identical to D60 is D60 (item 4).
        self.alias = {a: ("d60" if same.get(a) else a) for a in A_ARMS}
        self.strongest = self.reach["strongest_arm"]
        self.wstar = self.strongest
        self.cost, self.witnesses = self._costs()
        self.replay = self._replay_times()

    def base(self, arm):
        arm = self.alias[arm]
        t = self.t_walk[arm]
        if not t:
            return 10
        return max(1, min(MAX_WALKS, math.floor(10 * self.t_walk["d60"] / t)))

    def extra(self, group, arm):
        arm = self.alias[arm]
        c = self.cost.get(group, 0.0)
        return math.ceil(c / self.t_walk[arm]) if self.t_walk[arm] else 0

    def _costs(self):
        """Each group's cost (generation plus replay) and witness count, from d60's measure."""
        cost, wit, writes_gen = {}, {}, 0.0
        for r in self.measure["d60"]:
            k, fam = r.get("kind"), r.get("family")
            if k == "family":
                if "error" in r:
                    wit[fam] = None
                    continue
                cost[fam] = cost.get(fam, 0.0) + r.get("gen_seconds", 0.0)
                wit[fam] = r.get("witnesses", 0)
                if fam == "writes":
                    writes_gen = r.get("gen_seconds", 0.0)
            elif k == "family_done":
                cost[fam] = cost.get(fam, 0.0) + r.get("seconds", 0.0)
            elif k == "witness" and fam == "writes":
                g = r.get("group")
                cost[g] = cost.get(g, 0.0) + r.get("seconds", 0.0)
                wit[g] = wit.get(g, 0) + 1
        for g in list(cost):
            if g.startswith("writes:"):
                cost[g] += writes_gen
        gen = {
            r["family"]: r.get("gen_seconds", 0.0)
            for r in self.measure["d60"]
            if r.get("kind") == "family" and "error" not in r
        }
        self.gen = gen
        return cost, wit

    def _replay_times(self):
        """Median over the replay-time rounds of each family's and corpus's replay."""
        by = {}
        for r in read_jsonl(EVAL / "measure" / f"{self.p}-replay.jsonl"):
            if r.get("kind") == "family_done":
                by.setdefault(r["family"], []).append(r["seconds"])
            elif r.get("kind") == "corpus_done" and "seconds" in r:
                by.setdefault(r["name"], []).append(r["seconds"])
        return {k: statistics.median(v) for k, v in by.items()}

    def fill(self, replay, cost):
        """Item 14's fill: W* walks after a replay, and whether it overran."""
        tw = self.t_walk[self.alias[self.wstar]]
        left = self.T - replay - cost / 20
        return max(0, min(MAX_WALKS, math.floor(left / tw))), left < 0

    def corpora(self, family, mutant, spec):
        """The five R's of `family`: (name, replay time) for the clean spec or a wrong model."""
        tw = self.t_walk[self.alias[self.wstar]]
        if spec:
            lst = self.corpus.get("by_mutant", {}).get(mutant)
            if lst is None:
                return None
            return [(c["name"], len(c["walks"]) * tw) for c in lst if c["family"] == family]
        return [
            (c["name"], self.replay.get(c["name"], len(c["walks"]) * tw))
            for c in self.corpus.get("default", [])
            if c["family"] == family
        ]


# ---------------------------------------------------------------- mutants


def mutant_sets(t, pair):
    """(id, arm of mutants: impl or spec, is a deletion) for every mutant 3c runs on `t`."""
    name = "paxos" if pair == "paxos1" else pair
    mdir = EVAL / "mutants"
    sample = None
    if t == "multipaxos":
        sample = json.loads((mdir / "multipaxos-3c.json").read_text())
    elif ADDENDUM and (mdir / f"{name}-3c.json").exists():
        sample = json.loads((mdir / f"{name}-3c.json").read_text())
    out = []
    for file, kind in ((f"{name}.json", "impl"), (f"{name}-del.json", "impl"), (f"{name}-spec.json", "spec")):
        path = mdir / file
        if not path.exists():
            continue
        for m in json.loads(path.read_text())["mutants"]:
            if not m["viable"]:
                continue
            if kind == "spec" and m.get("genre") not in ("wrong", "same-counts"):
                continue
            if sample is not None and m["id"] not in sample["implementation" if kind == "impl" else "spec"]:
                continue
            out.append((m["id"], kind, "-del-" in m["id"]))
    return out


class Target:
    def __init__(self, name, pairs, triage):
        self.name = name
        self.pairs = [Pair(p) for p in pairs]
        self.mutants = {}
        for p in pairs:
            for mid, kind, is_del in mutant_sets(name, p):
                self.mutants[mid] = (kind, is_del)
        self.triage = triage
        self.runs = {}

    def run(self, pair, arm, stage, mid):
        key = (pair.p, arm, stage, mid)
        if key not in self.runs:
            a = pair.alias[arm]
            d = base_dir(pair.p, a) if stage == "base" else stage3_dir(pair.p, a)
            self.runs[key] = Run(read_jsonl(d / f"{mid}.jsonl"))
        return self.runs[key]

    def kills(self, mid, arm, stage, seeds, limit_of):
        """Per seed, whether `arm` kills `mid` (either model pair), within limit_of(pair, arm)
        walks; None where a run can't say."""
        out = []
        for s in seeds:
            vals = [self.run(pr, arm, stage, mid).kill(s, limit_of(pr, arm)) for pr in self.pairs]
            out.append(or_col(vals))
        return out

    def base_kills(self, mid, arm):
        return self.kills(mid, arm, "base", BASE_SEEDS, lambda pr, a: pr.base(a))

    def killed_by(self, mid):
        out = set()
        for pr in self.pairs:
            out |= self.run(pr, "d60", "s3", mid).killed_by
        return out

    def yields(self, group):
        """Whether `group` yields witnesses on this target (a target where it did not generate
        counts as one with witnesses, item 8); and whether it generated anywhere."""
        vals = [pr.witnesses.get(group, 0) for pr in self.pairs]
        return any(v is None or v > 0 for v in vals), all(v is not None for v in vals)


# ---------------------------------------------------------------- the rule


def analyse(targets):
    res = {"targets": {}, "problems": []}
    contested, real, eligible, a_contested = {}, {}, {}, {}
    for t in targets:
        info = {"mutants": len(t.mutants)}
        for mid, (kind, is_del) in sorted(t.mutants.items()):
            base = {a: t.base_kills(mid, a) for a in A_ARMS}
            if any(None in base[a] for a in ARMS):
                res["problems"].append(f"{mid}: stage 1 incomplete")
                continue
            k = {a: sum(1 for v in base[a] if v) for a in A_ARMS}
            s60_known = None not in base["s60"]
            is_contested = all(k[a] < 10 for a in ARMS)
            tri = t.triage.get(mid, {}).get("verdict")
            if is_contested:
                contested[(t.name, mid)] = k
                fam_kill = bool(t.killed_by(mid) & set(FAMILIES))
                if any(k[a] > 0 for a in ARMS):
                    label = "real"
                elif tri is None:
                    res["problems"].append(f"{mid}: killed on no seed and not triaged")
                    label = None
                elif ADDENDUM and tri == "equivalent" and s60_known and k["s60"] > 0:
                    label = "real"
                    res.setdefault("triage_errors", []).append(mid)
                elif ADDENDUM and tri == "equivalent":
                    # Item 18: corrected per family, by that family's own witnesses only.
                    label = tri
                    res.setdefault("equiv_fams", {})[(t.name, mid)] = sorted(
                        t.killed_by(mid) & set(FAMILIES))
                elif tri == "equivalent" and ((s60_known and k["s60"] > 0) or fam_kill):
                    label = "real"
                    res.setdefault("triage_errors", []).append(mid)
                else:
                    label = tri
                if ADDENDUM and label == "real" and any(k[a] > 0 for a in ARMS):
                    res.setdefault("base_killed", set()).add((t.name, mid))
                if label == "real" and ADDENDUM:
                    real[(t.name, mid)] = (kind, is_del)
                elif label == "real":
                    real[(t.name, mid)] = (kind, is_del)
                    rs, bar = rerun_seeds(t.name)
                    ok = all(k[a] <= 3 for a in ARMS)
                    if not ok:
                        rr = {a: t.kills(mid, a, "s3", rs, lambda pr, a: pr.base(a)) for a in ARMS}
                        if any(None in v for v in rr.values()):
                            res["problems"].append(f"{mid}: item 6 rerun incomplete")
                        ok = all(sum(1 for v in rr[a] if v) <= bar for a in ARMS)
                    if ok:
                        eligible[(t.name, mid)] = (kind, is_del)
            # A-contested (item 13): some arm of the four kills it on some base seed, or it is
            # triaged real; and some arm misses it on some base seed.
            some_kill = any(k[a] > 0 for a in A_ARMS) or tri == "real" or (t.name, mid) in real
            some_miss = any(k[a] < 10 for a in A_ARMS)
            if some_kill and some_miss:
                a_contested[(t.name, mid)] = (kind, is_del)
        res["targets"][t.name] = info
    if ADDENDUM:
        res["contested"] = len(contested)
        res["real"] = sorted(m for _, m in real)
        if SUFFICIENCY_ONLY:
            res["sufficiency"] = sufficiency18(targets, real, res)
            return res
        res["B"] = question_b18(targets, real, res)
        res["verdict"] = verdict18(res)
        res.pop("base_killed", None)
        res["equiv_fams"] = {m: f for (_, m), f in sorted(res.get("equiv_fams", {}).items())}
        return res
    res["contested"] = len(contested)
    res["real"] = sorted(m for _, m in real)
    res["eligible"] = sorted(m for _, m in eligible)
    res["a_contested"] = sorted(m for _, m in a_contested)
    res["kill_sufficient"] = sufficient(eligible, 8, 3)
    res["kills"] = counted(targets, real, eligible, res)
    res["A"] = question_a(targets, a_contested)
    res["B"] = question_b(targets, real, res)
    res["verdict"] = verdict(res)
    res["C"] = question_c()
    return res


def per_target(keys):
    by = {}
    for t, m in keys:
        by[t] = by.get(t, 0) + 1
    return by


def sufficient(keys, need, targets):
    by = per_target(keys)
    total = sum(by.values())
    return total >= need and len(by) >= targets and all(v <= total / 2 for v in by.values())


def counted(targets, real, eligible, res):
    """Counted kills per group (item 6), the shortlist (item 8) and per-arm counts (item 9)."""
    tmap = {t.name: t for t in targets}
    groups = set(FAMILIES)
    for t in targets:
        for pr in t.pairs:
            groups |= {g for g in pr.witnesses if g.startswith("writes:")}
    out = {}
    for g in sorted(groups):
        kills, per_arm, luck = [], {a: [] for a in ARMS}, 0.0
        for (tn, mid), (kind, is_del) in sorted(real.items()):
            t = tmap[tn]
            if g not in t.killed_by(mid):
                continue

            def lim(pr, a):
                return pr.base(a) + pr.extra(g, a)

            ten = {a: t.kills(mid, a, "s3", BASE_SEEDS, lim) for a in ARMS}
            if any(None in v for v in ten.values()):
                res["problems"].append(f"{mid}: {g}'s extra walks incomplete")
                continue
            rs, bar = rerun_seeds(tn)
            n10 = {a: sum(ten[a]) for a in ARMS}
            forty = {}

            def misses(a):
                # One arm alone (item 9), or every arm (item 6) through all().
                if n10[a] == 0:
                    return True
                if n10[a] == 10:
                    return False
                if a not in forty:
                    forty[a] = t.kills(mid, a, "s3", rs, lim)
                return None not in forty[a] and sum(forty[a]) <= bar

            if all(n10[a] == 0 for a in ARMS):
                ok = True
            elif any(n10[a] == 10 for a in ARMS):
                ok = False
            else:
                for a in ARMS:
                    forty.setdefault(a, t.kills(mid, a, "s3", rs, lim))
                if any(None in v for v in forty.values()):
                    res["problems"].append(f"{mid}: {g}'s rerun seeds incomplete")
                ok = all(None not in forty[a] and sum(forty[a]) <= bar for a in ARMS)
            if ok:
                kills.append((tn, mid, is_del))
                cols = []
                for pr in t.pairs:
                    run = t.run(pr, pr.strongest, "base", mid)
                    cols.append([run.kill(s, pr.base(pr.strongest)) for s in BASE_SEEDS])
                rate = sum(1 for col in zip(*cols) if or_col(col)) / 10
                luck += 1 - rate
            for a in ARMS:
                if misses(a):
                    per_arm[a].append(mid)
        n_targets = per_target([(tn, m) for tn, m, _ in kills])
        is_op = g.startswith("writes:")
        need, need_t = (2, 2) if is_op else (4, 3)

        def short(ks):
            by = per_target([(tn, m) for tn, m, _ in ks])
            total = sum(by.values())
            ok = total >= need and len(by) >= need_t
            return ok and (is_op or all(v <= total / 2 for v in by.values()))

        ylds = [tn for tn in tmap if tmap[tn].yields(g)[0]]
        elig = [(tn, m) for (tn, m) in eligible if tn in ylds]
        assessable = sufficient(elig, need, need_t) if not is_op else (
            len(elig) >= 2 and len(per_target(elig)) >= 2
        )
        out[g] = {
            "counted": [m for _, m, _ in kills],
            "by_target": n_targets,
            "shortlisted": short(kills),
            "shortlisted_without_deletions": short([k for k in kills if not k[2]]),
            "assessable": assessable,
            "assessed_on": ylds,
            "per_arm": per_arm,
            "luck_removed": luck,
            "labels": {mid: reach_label(tmap[tn], g, mid) for tn, mid, _ in kills},
        }
    return out


def reach_label(t, g, mid):
    """item 4: 'reach' when no arm's walks reach any killing witness's goal, else 'luck'."""
    kind = t.mutants[mid][0]
    seen_any, matched = False, False
    for pr in t.pairs:
        ws = t.run(pr, "d60", "s3", mid).killing_witnesses.get(g, [])
        if kind == "spec":
            r = pr.corpus.get("by_mutant_reach", {}).get(mid)
            if r is None:
                return "unknown (no wrong-model walks)"
            counts, gmap = r["counts"], r["goal_map"]
        else:
            counts, gmap = pr.reach["counts"], pr.corpus.get("goal_map", {})
        schemes = ["uniform", "d300", pr.reach["w60"]]
        for w in ws:
            action, _, gid = w.partition("#")
            goal = "action:" + action if g == "actions" else gmap.get(gid)
            if goal is None:
                continue
            matched = True
            if any(counts.get(s, {}).get(goal, 0) > 0 for s in schemes):
                seen_any = True
    if not matched:
        return "unmatched"
    return "luck" if seen_any else "reach"


# ---------------------------------------------------------------- A


def question_a(targets, a_contested):
    tmap = {t.name: t for t in targets}
    per = {}
    for t in targets:
        ms = sorted(m for (tn, m) in a_contested if tn == t.name)
        seeds = held_seeds(t.name)
        rows = {}
        for m in ms:
            ks = {a: t.kills(m, a, "s3", seeds, lambda pr, a: pr.base(a)) for a in A_ARMS}
            if any(None in v for v in ks.values()):
                continue
            rows[m] = ks
        per[t.name] = rows
    decide = [tn for tn, rows in per.items() if len(rows) >= 5]
    out = {"targets": {tn: len(rows) for tn, rows in per.items()}, "deciding": decide}
    means = {
        tn: {a: statistics.mean(delay(p_walks(r[a])) for r in rows.values()) for a in A_ARMS}
        for tn, rows in per.items()
        if rows
    }
    out["mean_delay"] = means
    if len(decide) < 2:
        out["result"] = "insufficient: D60 stays"
        return out
    pooled = {a: statistics.mean(means[tn][a] for tn in decide) for a in A_ARMS}
    out["pooled"] = pooled
    qualifies = {}
    for c in ["d300", "w60", "s60"]:
        if all(tmap[tn].pairs[i].alias[c] == "d60" for tn in decide for i in range(len(tmap[tn].pairs))):
            qualifies[c] = {"identical to D60": True}
            continue
        rng = SplitMix64(fnv1a64("3c:A:" + c))
        reps = {tn: [] for tn in decide}
        for _ in range(REPS):
            for tn in [t.name for t in targets if t.name in decide]:
                rows = per[tn]
                ids = sorted(rows, key=lambda m: m.encode())
                drawn = [ids[rng.index(len(ids))] for _ in ids]
                diffs = []
                for m in drawn:
                    n = len(rows[m]["d60"])
                    idx = [rng.index(n) for _ in range(n)]
                    kc = [rows[m][c][i] for i in idx]
                    kd = [rows[m]["d60"][i] for i in idx]
                    diffs.append(delay(p_walks(kc)) - delay(p_walks(kd)))
                reps[tn].append(statistics.mean(diffs))
        upper = {tn: nearest_rank(sorted(v), 95) for tn, v in reps.items()}
        non_inferior = all(u < 0.5 for u in upper.values())
        better = pooled["d60"] - pooled[c]
        qualifies[c] = {
            "upper_95": upper,
            "non_inferior": non_inferior,
            "pooled_gain": better,
            "qualifies": non_inferior and better >= 1,
        }
    out["challengers"] = qualifies
    q = [c for c, v in qualifies.items() if v.get("qualifies")]
    out["result"] = (min(q, key=lambda c: pooled[c]) + " replaces D60") if q else "D60 stays"
    return out


# ---------------------------------------------------------------- B


def rare_targets(targets, family):
    """Deciding targets where `family` has rare witness goals (item 12)."""
    out = []
    for t in targets:
        rare = 0
        for pr in t.pairs:
            arm = pr.strongest
            scheme = {"d60": "uniform", "d300": "d300", "w60": pr.reach["w60"]}[arm]
            counts = pr.reach["counts"][scheme]
            goals = pr.corpus.get("family_goals", {}).get(family, [])
            rare += sum(1 for g in goals if counts.get(g, 0) < GATE)
        if rare:
            out.append(t.name)
    return out


def b_rows(targets, real, family, problems):
    """Per target in F's statistic: per mutant, per-seed kills of each config and the replay
    kills, or the reason the target gives delta 0."""
    rows = {}
    for t in targets:
        ms = sorted(m for (tn, m) in real if tn == t.name)
        if not ms:
            continue  # no real contested mutants: left out of everything
        yields, generated = t.yields(family)
        if not yields:
            continue
        if not generated:
            rows[t.name] = {"zero": "did not generate"}
            continue
        seeds = held_seeds(t.name)
        overrun = False
        per_m = {}
        for m in ms:
            kind = t.mutants[m][0]
            cfg = {}
            for a in ARMS:
                cfg[a] = t.kills(m, a, "s3", seeds, lambda pr, a: pr.base(a))
            # W*+F: replay kill and the fill's walk kills.
            f_kill = family in t.killed_by(m)
            fill_walks = []
            for pr in t.pairs:
                fill, over = pr.fill(pr.replay.get(family, 0.0), pr.gen.get(family, 0.0))
                overrun |= over
                run = t.run(pr, pr.wstar, "s3", m)
                fill_walks.append([run.kill(s, fill) for s in seeds])
            cfg["F"] = [or_col(col) for col in zip(*fill_walks)]
            # W*+R, per R: replay kill (either pair) and its fill's walk kills.
            rs = []
            for i in range(5):
                rk, walks = False, []
                for pr in t.pairs:
                    cs = pr.corpora(family, m, kind == "spec")
                    killed = None
                    if cs is not None and len(cs) == 5:
                        name, replay = cs[i]
                        killed = t.run(pr, "d60", "s3", m).corpora.get(name)
                    if killed is None:
                        rk = None
                        break
                    fill, _ = pr.fill(replay, 20 * pr.t_walk[pr.alias[pr.wstar]])
                    rk = rk or killed
                    w = t.run(pr, pr.wstar, "s3", m)
                    walks.append([w.kill(s, fill) for s in seeds])
                if rk is None:
                    rs = None
                    break
                rs.append((rk, [or_col(col) for col in zip(*walks)]))
            if rs is None or any(None in v for v in cfg.values()) or any(None in w for _, w in rs):
                problems.append(f"{m}: B's runs or corpora incomplete for {family}")
                continue
            per_m[m] = {"cfg": cfg, "pF": 1.0 if f_kill else 0.0, "R": rs}
        rows[t.name] = {"zero": "overrun" if overrun else None, "mutants": per_m}
    return rows


def config_delays(row, idx, n_delay=N):
    """Delays of each config of one mutant over seed indexes `idx`."""
    def p(ks):
        return p_walks([ks[i] for i in idx])

    d = {a: delay(p(row["cfg"][a]), n_delay) for a in ARMS}
    pf = 1 - (1 - row["pF"]) * (1 - p(row["cfg"]["F"]))
    d["F"] = delay(pf, n_delay)
    d["R"] = statistics.mean(
        delay(1 - (1 - (1.0 if rk else 0.0)) * (1 - p(w)), n_delay) for rk, w in row["R"]
    )
    return d


def control(ds_by_m):
    """Item 14's control: the lowest mean delay of D60, D300, W60 and W*+R (ties in order)."""
    names = ARMS + ["R"]
    means = {c: statistics.mean(d[c] for d in ds_by_m.values()) for c in names}
    return min(names, key=lambda c: (means[c], names.index(c)))


def delta_of(rows, pick, n_delay=N):
    """delta_F and its per-target means; `pick(target, mutant)` gives seed indexes."""
    per_t = {}
    for tn, r in rows.items():
        if r["zero"]:
            per_t[tn] = 0.0
            continue
        ms = r["mutants"]
        if not ms:
            continue
        ds = {m: config_delays(row, pick(tn, m), n_delay) for m, row in ms.items()}
        c = control(ds)
        vals = []
        for m, d in ds.items():
            delta = d[c] - d["F"]
            vals.append(min(0.0, delta) if ms[m]["pF"] == 0 else delta)
        per_t[tn] = statistics.mean(vals)
    return (statistics.mean(per_t.values()) if per_t else 0.0), per_t


def b_stat(entry, rows, order, fam, seed, uncounted):
    """Item 14's statistic over `rows` (control, delta, interval, noise floor, bar, spread),
    into `entry`. `uncounted` targets enter the mean, the positive sum and the 75% cap but not
    the count of 2 (item 18: hints)."""
    full = {tn: list(range(len(held_seeds(tn)))) for tn in order}
    delta, per_t = delta_of(rows, lambda tn, m: full[tn])
    entry["delta"] = delta
    entry["per_target"] = per_t
    entry["delta_N5"] = delta_of(rows, lambda tn, m: full[tn], 5)[0]
    entry["delta_N100"] = delta_of(rows, lambda tn, m: full[tn], 100)[0]
    entry["overruns"] = [tn for tn, r in rows.items() if r["zero"] == "overrun"]
    any_kill = any(row["pF"] > 0 for r in rows.values() if not r["zero"] for row in r["mutants"].values())
    rng = SplitMix64(fnv1a64(seed + fam))
    drawing = [tn for tn in order if tn in rows]
    reps = []
    for _ in range(REPS):
        sub = {}
        for tn in drawing:
            r = rows[tn]
            if r["zero"]:
                sub[tn] = r
                continue
            ids = sorted(r["mutants"], key=lambda m: m.encode())
            if not ids:
                continue
            drawn = [ids[rng.index(len(ids))] for _ in ids]
            n = len(held_seeds(tn))
            ms = {}
            for j, m in enumerate(drawn):
                ms[(j, m)] = (r["mutants"][m], [rng.index(n) for _ in range(n)])
            sub[tn] = {"zero": None, "mutants": {k: v[0] for k, v in ms.items()}, "idx": {k: v[1] for k, v in ms.items()}}
        reps.append(delta_of(sub, lambda tn, m: sub[tn]["idx"][m])[0])
    reps.sort()
    entry["interval_90"] = [nearest_rank(reps, 5), nearest_rank(reps, 95)]
    # Noise floor: the control on one half of the seeds against the other.
    noise = []
    for _ in range(SPLITS):
        halves = {}
        for tn in drawing:
            n = len(held_seeds(tn))
            idx = list(range(n))
            for i in range(n - 1, 0, -1):
                j = rng.index(i + 1)
                idx[i], idx[j] = idx[j], idx[i]
            halves[tn] = (idx[: n // 2], idx[n // 2 :])
        per = {}
        for tn in drawing:
            r = rows[tn]
            if r["zero"]:
                per[tn] = 0.0
                continue
            ms = r["mutants"]
            if not ms:
                continue
            d1 = {m: config_delays(row, halves[tn][0]) for m, row in ms.items()}
            d2 = {m: config_delays(row, halves[tn][1]) for m, row in ms.items()}
            c1, c2 = control(d1), control(d2)
            per[tn] = statistics.mean(d1[m][c1] - d2[m][c2] for m in ms)
        noise.append(abs(statistics.mean(per.values())) if per else 0.0)
    noise.sort()
    floor = noise[189]
    bar = max(1.0, 2 * floor)
    pos = {tn: v for tn, v in per_t.items() if v > 0}
    counted_pos = [tn for tn in pos if tn not in uncounted]
    spread = len(counted_pos) >= 2 and all(v <= 0.75 * sum(pos.values()) for v in pos.values())
    entry.update(noise_floor=floor, bar=bar)
    passed = any_kill and delta >= bar and entry["interval_90"][0] > 0 and spread
    entry["result"] = "pass" if passed else "fail"
    if not any_kill:
        entry["why"] = "no witness kills any mutant (p_F = 0 throughout)"


def question_b(targets, real, res):
    out = {}
    order = [t.name for t in targets]
    for fam in FAMILIES:
        rows = b_rows(targets, real, fam, res["problems"])
        rare = rare_targets(targets, fam)
        gen_targets = [tn for tn, r in rows.items() if r["zero"] != "did not generate"]
        n_real = sum(
            1 for (tn, m) in real if tn in gen_targets
        )
        entry = {"rare_targets": rare, "real_contested_with_witnesses": n_real}
        if len(rare) < 2 or n_real < 8:
            entry["result"] = "insufficient"
            out[fam] = entry
            continue
        b_stat(entry, rows, order, fam, "3c:B:", set())
        out[fam] = entry
    return out


# ---------------------------------------------------------------- verdicts and C


def verdict(res):
    out = {}
    for fam in FAMILIES:
        k = res["kills"].get(fam, {})
        if k.get("shortlisted"):
            row = "shortlisted"
        elif res["kill_sufficient"] and k.get("assessable"):
            row = "not shortlisted"
        else:
            row = "unassessed/insufficient"
        b = res["B"][fam]["result"]
        table = {
            ("shortlisted", "pass"): "stays",
            ("shortlisted", "fail"): "stays",
            ("shortlisted", "insufficient"): "stays",
            ("not shortlisted", "pass"): "stays",
            ("not shortlisted", "fail"): "moves",
            ("not shortlisted", "insufficient"): "moves",
            ("unassessed/insufficient", "pass"): "stays",
            ("unassessed/insufficient", "fail"): "moves",
            ("unassessed/insufficient", "insufficient"): "stays, marked unproven",
        }
        out[fam] = {"kills": row, "B": b, "verdict": table[(row, b)]}
        if k.get("shortlisted") and not k.get("shortlisted_without_deletions"):
            out[fam]["note"] = "kept only through deletion mutants"
    for g, k in res["kills"].items():
        if not g.startswith("writes:"):
            continue
        if k["shortlisted"]:
            v = "stays"
        elif res["kill_sufficient"] and k["assessable"]:
            v = "moves"
        else:
            v = "stays, marked unproven"
        out[g] = {"kills": "shortlisted" if k["shortlisted"] else "not shortlisted", "verdict": v}
    return out


def question_c():
    path = EVAL / "lint" / "labels.json"
    if not path.exists():
        return {"result": "not run"}
    labels = json.loads(path.read_text())
    goals = labels["goals"]
    by_t = per_target([(g["target"], g["goal"]) for g in goals])
    if len(goals) < 10 or len(by_t) < 3:
        return {"result": "insufficient", "goals": len(goals), "targets": len(by_t)}
    bad = sum(1 for g in goals if g["majority"] in ("dead code", "too narrow"))
    return {
        "goals": len(goals),
        "targets": by_t,
        "dead_or_narrow": bad,
        "result": "lint" if bad > len(goals) / 2 else "no lint",
    }


# ---------------------------------------------------------------- the addendum (item 18)


def sufficiency18(targets, real, res):
    """Item 18's Sufficiency per family, from stage-1 data and the triage (fixed before stage 3).
    A new target counts when it is not hints, the family has a rare witness goal there, it has
    at least 4 real contested mutants some arm kills on some seed of 0 to 9, and the family
    yields witnesses there. Assessable: at least 2 count, and item 14's test (rare goals on 2
    deciding targets, 8 real contested mutants where the family generated) without hints."""
    new = {n for n, _ in ADD_TARGETS}
    killed = res.get("base_killed", set())
    out = {}
    for fam in B18_FAMILIES:
        rare = [tn for tn in rare_targets(targets, fam) if tn not in HINTS]
        counting = []
        for t in targets:
            if t.name not in new or t.name in HINTS or t.name not in rare:
                continue
            n = sum(1 for (tn, m) in killed if tn == t.name)
            if n >= 4 and all(t.yields(fam)):
                counting.append(t.name)
        gen = [t.name for t in targets if t.name not in HINTS and all(t.yields(fam))]
        n_real = sum(1 for (tn, m) in real if tn in gen)
        out[fam] = {"counting_targets": counting, "rare_targets": rare,
                    "real_contested_with_witnesses": n_real,
                    "assessable": len(counting) >= 2 and len(rare) >= 2 and n_real >= 8}
    return out


def question_b18(targets, real, res):
    """B for actions, guards and writes over 3c's deciding targets plus the admitted ones,
    computed with hints and without it; Sufficiency is read from eval/sufficiency18.json."""
    path = EVAL / "sufficiency18.json"
    if path.exists():
        suff = json.loads(path.read_text())
    elif is_fixture():
        suff = sufficiency18(targets, real, res)
    else:
        res["problems"].append("no eval/sufficiency18.json: Sufficiency is fixed before stage 3")
        suff = {f: {"assessable": False} for f in B18_FAMILIES}
    equiv = res.get("equiv_fams", {})
    out = {}
    for fam in B18_FAMILIES:
        entry = {"sufficiency": suff[fam], "seed": "3c+18:B:" + fam}
        if not suff[fam]["assessable"]:
            entry["result"] = "insufficient"
            out[fam] = entry
            continue
        real_f = dict(real)
        for (tn, m), fams in equiv.items():
            if fam in fams:
                real_f[(tn, m)] = targets_by_name(targets)[tn].mutants[m]
        entry["corrected_real"] = sorted(m for (tn, m) in real_f if (tn, m) not in real)
        results = {}
        for name, excl in (("without_hints", True), ("with_hints", False)):
            ts = [t for t in targets if not (excl and t.name in HINTS)]
            rows = b_rows(ts, real_f, fam, res["problems"])
            sub = {}
            b_stat(sub, rows, [t.name for t in ts], fam, "3c+18:B:", HINTS)
            results[name] = sub
        entry.update(results)
        entry["result"] = "pass" if all(r["result"] == "pass" for r in results.values()) else "fail"
        out[fam] = entry
    return out


def is_fixture():
    """The positive fixture (eval/fixtures18/*) computes Sufficiency and skips the git order
    check; nothing else may."""
    return (Path(__file__).resolve().parent / "fixtures18") in EVAL.parents


def dropped18():
    """Targets dropped by a clean false alarm or a second crash after the freeze
    (eval/dropped18.json, written by run3c.sh)."""
    path = EVAL / "dropped18.json"
    return set(json.loads(path.read_text())) if path.exists() else set()


def targets_by_name(targets):
    return {t.name: t for t in targets}


def verdict18(res):
    """Row 3 (kills unassessed) with the new B; insufficient keeps the 3c verdict."""
    out = {}
    table = {"pass": "stays", "fail": "moves"}
    for fam in B18_FAMILIES:
        b = res["B"][fam]["result"]
        out[fam] = {"kills": "unassessed/insufficient", "B": b,
                    "verdict": table.get(b, VERDICT_3C[fam])}
    return out


def stage3_order_violations(eval_dir):
    """Stage-3 run files of new targets committed before eval/triage18.json (refused)."""
    import subprocess

    def g(*a):
        return subprocess.run(["git", "-C", str(eval_dir), *a], capture_output=True, text=True)

    if g("rev-parse", "--git-dir").returncode != 0:
        return ["not in a git repository"]
    tri = g("log", "--format=%H", "--diff-filter=A", "--", "triage18.json").stdout.split()
    out = []
    for n, pairs in ADD_TARGETS:
        for p in pairs:
            for arm in A_ARMS:
                d = stage3_dir(p, arm)
                if not d.exists():
                    continue
                if g("status", "--porcelain", "--", str(d)).stdout.strip():
                    out.append(f"{d.name}: uncommitted stage-3 runs")
                first = g("log", "--format=%H", "--reverse", "--diff-filter=A", "--", str(d)).stdout.split()
                if not first:
                    continue
                if not tri:
                    out.append(f"{d.name}: stage-3 runs but no committed triage18.json")
                elif first[0] == tri[-1] or g("merge-base", "--is-ancestor", tri[-1], first[0]).returncode != 0:
                    out.append(f"{d.name}: stage-3 runs committed before triage18.json")
    return out


def markdown18(res):
    L = ["# Addendum report (eval/RULE.md item 18)", "",
         "Generated by `eval/report3c.py --addendum`. B for actions, guards and writes over 3c's "
         "deciding targets plus the admitted ones; the kill row stays row 3. This is a second "
         "look at B for three families after 3c's first (item 15's multiplicity note).", ""]
    if res["problems"]:
        L += ["## Problems", ""] + [f"- {p}" for p in res["problems"]] + [""]
    L += [f"Real contested mutants: {len(res['real'])}; equivalent ones corrected per family: "
          f"{json.dumps(res.get('equiv_fams', {}))}.", "", "## B", ""]
    for fam, e in res["B"].items():
        L.append(f"- **{fam}**: {e['result']}. " + json.dumps({k: v for k, v in e.items() if k != "result"}, sort_keys=True))
    L += ["", "## Verdicts", "", "| family | kills | B | verdict |", "|---|---|---|---|"]
    for f, v in res["verdict"].items():
        L.append(f"| {f} | {v['kills']} | {v['B']} | {v['verdict']} |")
    return "\n".join(L) + "\n"


# ---------------------------------------------------------------- output


def markdown(res):
    L = ["# Run 3c report", "", "Generated by eval/report3c.py from eval/runs/ (eval/RULE.md v4).", ""]
    if res["problems"]:
        L += ["## Problems (resolve before reading the verdicts)", ""]
        L += [f"- {p}" for p in res["problems"]] + [""]
    L += [
        "## Mutants (items 5 and 6)",
        "",
        f"- Contested: {res['contested']}; real contested: {len(res['real'])}; eligible: "
        f"{len(res['eligible'])}; A-contested: {len(res['a_contested'])}.",
        f"- Kill question sufficient (8 eligible over 3 targets, none over half): "
        f"{res['kill_sufficient']}.",
    ]
    if res.get("triage_errors"):
        L.append(f"- Triage errors: {', '.join(res['triage_errors'])}.")
    L += ["", "## Counted kills and the shortlist (items 6 to 9)", "",
          "| group | counted | by target | shortlisted | without deletions | assessable | D60 | D300 | W60 | luck removed |",
          "|---|---|---|---|---|---|---|---|---|---|"]
    for g, k in res["kills"].items():
        L.append(
            f"| {g} | {len(k['counted'])} | {k['by_target']} | {k['shortlisted']} | "
            f"{k['shortlisted_without_deletions']} | {k['assessable']} | "
            + " | ".join(str(len(k["per_arm"][a])) for a in ARMS)
            + f" | {k['luck_removed']:.2f} |"
        )
    L += ["", "Reach and luck labels of counted kills:", ""]
    for g, k in res["kills"].items():
        for m, lab in k["labels"].items():
            L.append(f"- {g} {m}: {lab}")
    a = res["A"]
    L += ["", "## A: the default walk (item 13)", "", f"Result: **{a['result']}**.", "",
          f"A-contested per target: {a['targets']}.", ""]
    for tn, means in a.get("mean_delay", {}).items():
        L.append(f"- {tn}: " + ", ".join(f"{k} {v:.2f}" for k, v in means.items()))
    for c, v in a.get("challengers", {}).items():
        L.append(f"- {c}: {v}")
    L += ["", "## B: detection delay (item 14)", ""]
    for fam, e in res["B"].items():
        L.append(f"- **{fam}**: {e['result']}. " + json.dumps({k: v for k, v in e.items() if k != 'result'}))
    L += ["", "## Verdicts (item 15)", "", "| family | kills | B | verdict |", "|---|---|---|---|"]
    for f, v in res["verdict"].items():
        L.append(f"| {f} | {v['kills']} | {v.get('B', '')} | {v['verdict']}{' (' + v['note'] + ')' if v.get('note') else ''} |")
    L += ["", "Two correlated chances per family (kills or B) over four families.", "",
          "## C: unreachable goals (item 16)", "", json.dumps(res["C"]), ""]
    return "\n".join(L)


def stage1():
    """After the base runs: the mutants to triage by hand (contested, killed on no seed) and
    the ones stage 3 runs (some arm of the four misses them on some base seed), per model pair
    and set, into eval/stage3.json."""
    out, triage = {}, []
    for tn, pairs in ([x for x in ADD_TARGETS if x[0] not in dropped18()] if ADDENDUM else TARGETS):
        t = Target(tn, pairs, {})
        for mid, (kind, is_del) in sorted(t.mutants.items()):
            base = {a: t.base_kills(mid, a) for a in A_ARMS}
            if any(None in v for v in base.values()):
                print(f"{mid}: stage 1 incomplete", file=sys.stderr)
                continue
            k = {a: sum(1 for v in base[a] if v) for a in A_ARMS}
            if not any(k[a] < 10 for a in A_ARMS):
                continue
            if all(k[a] == 0 for a in ARMS):
                triage.append(mid)
            sset = "spec" if kind == "spec" else ("del" if is_del else "machine")
            for p in pairs:
                out.setdefault(p, {}).setdefault(sset, []).append(mid)
    (EVAL / ("stage3_18.json" if ADDENDUM else "stage3.json")).write_text(
        json.dumps({"runs": out, "triage": triage}, indent=1) + "\n")
    print(f"stage 3: {sum(len(v) for d in out.values() for v in d.values())} runs; to triage: {triage}")


def main():
    global EVAL, ADDENDUM
    if "--selftest" in sys.argv:
        return selftest()
    if "--eval" in sys.argv:
        EVAL = Path(sys.argv[sys.argv.index("--eval") + 1]).resolve()
    if "--addendum" in sys.argv:
        ADDENDUM = True
        return main18()
    if "--stage1" in sys.argv:
        return stage1()
    triage_path = EVAL / "triage3c.json"
    triage = json.loads(triage_path.read_text()) if triage_path.exists() else {}
    targets = [Target(n, ps, triage) for n, ps in TARGETS]
    res = analyse(targets)
    (EVAL / "report3c.json").write_text(json.dumps(res, indent=1, sort_keys=True, default=str) + "\n")
    (EVAL / "report3c.md").write_text(markdown(res))
    print(markdown(res))
    return problems_exit(res)


def problems_exit(res):
    """1 when the report lists problems: it is written, but its verdicts are not final."""
    if res["problems"]:
        print(f"{len(res['problems'])} problems: resolve them before reading the verdicts", file=sys.stderr)
        return 1
    return 0


def main18():
    """`--addendum`: `--stage1` (eval/stage3_18.json), `--sufficiency` (after triage18.json:
    eval/sufficiency18.json), or the report (eval/report18.{md,json})."""
    if "--stage1" in sys.argv:
        return stage1()
    if "--sufficiency" not in sys.argv and not is_fixture():
        bad = stage3_order_violations(EVAL)
        if bad:
            print("refused:\n" + "\n".join(bad), file=sys.stderr)
            return 1
    triage = {}
    for f in ("triage3c.json", "triage18.json"):
        if (EVAL / f).exists():
            triage.update(json.loads((EVAL / f).read_text()))
    drop = dropped18()
    targets = [Target(n, ps, triage) for n, ps in TARGETS + [x for x in ADD_TARGETS if x[0] not in drop]]
    if "--sufficiency" in sys.argv:
        if not (EVAL / "triage18.json").exists():
            print("triage first: eval/triage18.json", file=sys.stderr)
            return 1
        if (EVAL / "sufficiency18.json").exists():
            print("eval/sufficiency18.json exists; it is fixed once written", file=sys.stderr)
            return 1
        global SUFFICIENCY_ONLY
        SUFFICIENCY_ONLY = True
        suff = analyse(targets)["sufficiency"]
        (EVAL / "sufficiency18.json").write_text(json.dumps(suff, indent=1, sort_keys=True) + "\n")
        print(json.dumps(suff, indent=1, sort_keys=True))
        return 0
    res = analyse(targets)
    (EVAL / "report18.json").write_text(json.dumps(res, indent=1, sort_keys=True, default=str) + "\n")
    (EVAL / "report18.md").write_text(markdown18(res))
    if "--json-only" not in sys.argv:
        print(markdown18(res))
    return problems_exit(res)


def selftest():
    r = SplitMix64(1234567)
    assert r.next_u64() == 6457827717110365317
    assert abs(delay(1.0) - 1) < 1e-12 and abs(delay(0.0) - 20) < 1e-12
    assert nearest_rank(list(range(1, 201)), 95) == 190
    assert nearest_rank(list(range(2000)), 5) == 99
    print("ok")


if __name__ == "__main__":
    sys.exit(main())
