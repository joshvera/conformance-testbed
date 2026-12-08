# Pre-registration: mixed walk budgets (learned + W60)

Frozen Dec 8, 2026 by the commit that adds this file. The run is dispatched by a later
commit that changes only `eval/targets/learned/dispatch.json`, and is reported whatever it
shows. The code (`mix.py`, `s6.py`, `lw.py`, `.github/workflows/learned.yml`) and the reach
tables (`eval/reach`, `eval/targets/reach`) at the freeze commit are the registered ones.
Reviewed before the freeze by Fable (3/5 as drafted, no blockers; every required change is
applied here): `research/reports/Learned walk weights mix prereg (Fable review).md` in the
project files.

## Question

Section 6 (`../s6/REPORT.txt`, run 47975032308) found that learned weights (L60) raise
each target's weakest unit by 1.5× or more on 8 of 24 targets, leave it unchanged on 9,
and lower it on two_phase (0.71), while losing 5 to 30% on common goals on abort and drain
paths: units fail on 8 of 24 decided targets. Does spending only part of the walk budget on
L60, and the rest on the target's W60 scheme, keep section 6's no-regress rule while
keeping a useful part of the gain?

## Arms

4,000 walks per target, arm and learner seed k = 0..4 (Multi-Paxos 1,000, reported only).
L_k is relearned on fresh calibration seeds with the unchanged learner (`lw.learn`: CE loop,
box-clipped Luce fit, cap 16, 2,000 walks of 60 steps). Its jitter RNG stays
`Random(1000 + k)`, so fresh L_k share section 6's jitter draws and differ only through
walk seeds: this tests the learner's variability less than "relearned" suggests.

| arm | walks under L_k | walks under W60 | decided |
|---|---|---|---|
| MIX10 | the first 10% (400) | the rest | yes; a control, expected to fail the gain bar |
| MIXA | the first round(p_k · 4000) | the rest | yes |
| L60 | all | none | no (replication of section 6 on fresh seeds) |

**MIXA's p_k** (`mix.adaptive_p`) is set per target and seed before the arm's walks, from
estimation walks only: M = 2,000 W60 walks and 2,000 L_k walks. For every goal g W60
reaches there:
- points rule: up_g, the one-sided 95% upper bound of (W60 rate − L_k rate) in points,
  may cost at most budget_g at fraction p, where
  budget_g = max(0.25, 5 − 100 · 3.29 · sqrt((pw(1−pw) + pm(1−pm)) / 4000)),
  pm = max(pw − 0.03, 0): the 5-point bar less the comparison's noise at the goal's rate;
- ratio rule, goals with 30 to 199 W60 estimation hits: with r_lo the Katz lower bound of
  L_k / W60 on the estimation walks, p ≤ 0.25 / (1 − r_lo) when r_lo < 1;
- p_k = min(0.5, every cap).

The estimation walks are not part of the arm. Mixing is per walk: the mix's hit rate is the
convex combination of the two arms' rates; within an arm, walk i uses seed
`base + 4000k + i`, L walks first.

**Cost.** MIXA also uses 4,000 estimation walks per learner seed, and every arm uses L_k's
2,000 calibration walks; neither is counted in the arm's 4,000. What would enter the menu
is the procedure (learn, estimate, mix) at that cost.

## Seeds

Registered (none used before by any run, review or smoke test):

| use | seeds |
|---|---|
| calibration for L_k | 300000 + 2000k .. (300000–309999) |
| MIXA estimation, W60 | 310000–311999 |
| MIXA estimation, L_k | 320000 + 2000k .. (320000–329999) |
| W60 sample A (classifies units) | 330000–333999 |
| W60 sample B (the comparison) | 334000–337999 |
| MIX10 | 340000–359999 |
| MIXA | 360000–379999 |
| L60 | 380000–399999 |

Used before: 0–39, 1000–1099, 20000–47999, 100000–143999 (earlier gates and section 6);
200000–299999 (this draft's first seed plan, seen in small smoke tests of the runner, so
abandoned); 900000–927999 and 1200000–1299999 (Fable's review). `s6.labels` reads one walk
at seed 30000 for goal labels only.

## Rule (unchanged from section 6, `s6.units`)

Units are classified by sample A; sample B is tested against each of the arm's 5 seeds;
one-sided, z = 1.645.
- Common (A ≥ 400): Newcombe–Wilson lower bound of arm − W60 > −5 points.
- Rare (60 ≤ A < 400): Katz lower bound of arm / W60 > 0.5.
- Below the floor (A 1–59): one pooled unit (walks reaching any), same ratio test;
  report-only if A has fewer than 60 such walks.
- A unit fails if it fails for 3 or more of the 5 seeds. The A-against-B allowance check is
  reported, as in section 6.

The 5 seed tests share sample B, so they are not independent votes: a goal at a 50% W60
rate with a true 2-point drop fails its unit about 10% of the time (2.6% if B were drawn per
seed). MIX10 and MIXA share samples A and B and the L_k, so their outcomes are correlated.

## Gain bar (new; the trivial mix p = 0 passes no-regress)

Each decided target's **gain unit** is its weakest unit with data, fixed by sample A: the
pooled below-floor unit if sample A has at least 60 walks there, else the goal with the
fewest sample-A hits among those with at least 60. Its ratio is the median over the 5 seeds
of arm hits / sample B hits, with the Katz lower bound of that median seed. The gain bar
holds if the geometric mean of the ratios over the 24 decided targets is at least 1.10, and
the lower bound exceeds 1 on at least half of the targets whose gain unit has fewer than
3,800 sample-A hits (a saturated unit cannot gain).

1.10 sits just above what a single fixed split that passes no-regress can reach (MIX10's
projected 95th percentile is 1.10), which is why MIX10 is a control.

## Decision

An arm enters the W60 menu (as a mix: L_k on its fraction of walks) if no unit fails on any
of the 24 decided targets **and** the gain bar holds. If both arms enter, MIXA is preferred.
Section 6's per-target predictions were about L60 and are not reused; the L60 arm is
reported against section 6 for replication only. Multi-Paxos and the L60 arm cannot change
the decision. `mix.py report` prints a decision only if every decided target is present at
4,000 walks on this Spock commit; **a missing target makes the run incomplete, not a pass.**
A pass holds for these 24 targets: the parameters were fitted to them (two_phase and Raft
bind), so it is not evidence for a 25th target.

Descriptive, not decided: MIXA's p_k and its binding goal per seed; goals reached by at
least 3 of 5 arm seeds and by neither sample A nor B; the geometric mean with spec pairs
collapsed (admit, ebr, locks, paxos with their deep or single-decree variants).

## Projection (training side; not evidence)

P_FIXED = 0.10, the p_k rule (3.29, 0.25, cap 0.5), 1.10 and 3,800 were chosen on section
6's data (old seeds) with `mix_project.py --trials 1000 --seed 1` (deterministic): W60's
true rate per goal is the mean of section 6's samples A and B, L_k's is section 6's L60
seed k, every count is drawn binomially.

| arm | P(no-regress) | P(gain bar) | P(enters) | gain geometric mean 5/50/95% | targets failing (of 1,000 runs) |
|---|---|---|---|---|---|
| MIX10 | 0.945 | 0.039 | 0.038 | 1.067 / 1.083 / 1.100 | two_phase 31, raft 19, paxos 3 |
| MIXA | 0.958 | 1.000 | 0.958 | 1.213 / 1.233 / 1.254 | two_phase 21, raft 11, paxos 3, admit_deep 3, buddy 2 |

Projected MIXA p (median): two_phase 0.09, raft 0.10, paxos 0.17, admit_deep 0.19,
admit 0.22, lsm 0.24, buddy 0.26, paxos1 0.33, inbox 0.35, circbuf 0.40, abp 0.42, the rest
0.5. A fixed split above about 0.15 is projected to fail on two_phase and Raft (0.20: 41%
pass; 0.25: 6%), so one global ratio cannot carry much gain.

Limits: goals are drawn independently (pessimistic by about 5 points on no-regress, since
two_phase's abort goals are one event); section 6's five L60 vectors stand in for the fresh
ones (resampling them, Fable's review puts P(MIXA enters) near 0.93 for this rule without the ratio rule; for the draft rule it
was 0.80); rates from 4,000 walks are taken as truth.

## Execution

- spock `defca4653ed94b76575f75b8236742c78979ee06` (section 6's), raft-vote-testbed
  `51b396d07d41dd770dafafb09dfb545564a51eea` (main on Dec 8).
- Dispatch: a commit that sets `eval/targets/learned/dispatch.json` to exactly
  `{"experiment": "mix", "spock_ref": "defca4653ed94b76575f75b8236742c78979ee06", "raft_ref": "51b396d07d41dd770dafafb09dfb545564a51eea"}`.
  `.github/workflows/learned.yml` runs `mix.py run` per target; the collect job commits
  `mix/*.json` and `mix/REPORT.txt` (`mix.py report`, with the repository commit printed).
- No rerun except for infrastructure errors (a job that does not finish); any rerun is
  stated in the report. Seeds, bars and code are not changed after the dispatch.
