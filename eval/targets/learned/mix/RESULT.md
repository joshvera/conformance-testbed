# Result: mixed walk budgets (run 47985632512)

Pre-registered in `PREREG.md` (freeze 518c22c, dispatch fc20b65); results 7ae92de, report
`REPORT.txt`. Spock defca4653ed94b76575f75b8236742c78979ee06, raft-vote-testbed
51b396d07d41dd770dafafb09dfb545564a51eea. One attempt, no reruns. Fable's results review
(4/5 for the conclusion, every number reproduced independently):
`research/reports/Learned walk weights mix results (Fable review).md` in the project files.

## Decision (registered rule)

| arm | targets with a failed unit | gain geometric mean (24) | unsaturated units with lower bound > 1 | decision |
|---|---|---|---|---|
| MIX10 (10% learned) | 0 | 1.08 (bar 1.10) | 10 of 20 | does not enter |
| **MIXA** (per-target share) | **0** | **1.22** | **13 of 20** (bar 10) | **enters** |
| L60 alone (report only) | 10 (section 6's 8, plus buddy and ring) | 1.57 | 14 | fails no-regress |

Realized MIXA p (median over seeds): raft 0.08, ring 0.10, two_phase 0.13, admit_deep 0.16,
paxos 0.18, lsm 0.20, paxos1 0.25, admit 0.25, abp 0.26, circbuf 0.30, buddy 0.33,
inbox 0.36, ckpt 0.45, the other 11 at the 0.5 cap. ring is where the adaptive rule paid
off: the fresh learned vectors cut its `get` goal by about 20 points, unlike section 6's.

## Caveats (required with the decision)

1. **Cost.** The gain is per arm walk. Each learner seed also uses 2,000 calibration and
   4,000 estimation walks: 10,000 walks where W60 uses 4,000. It pays back only if one
   learned vector and p are reused for more than about 27,000 walks (not tested).
2. **Within the allowance, not no loss.** MIXA spends the 5-point allowance: it loses 3 to
   4.5 points on a near-universal goal on admit, inbox, lsm, buddy and ckpt. The closest
   unit (inbox) passed by 0.5 points. Redrawing counts at the observed rates, a replication
   fails no-regress about 1 time in 6, mostly on two_phase.
3. **Concentrated gain.** 57% of the log gain comes from locks, locks_deep and admit;
   without them the mean is 1.10, and with spec pairs collapsed 1.17. two_phase, paxos,
   raft, ring and circbuf gain nothing (0.98 to 1.13, not significant): the protocol
   targets are where the budget binds.
4. **locks' denominator.** Sample B was low there (294; about 345 per 4,000 over 24,000 W60
   walks). Corrected, locks' ratio is about 2.3 and the mean 1.21.
5. **Smaller than L60.** MIXA keeps 43% of pure L60's log gain (1.22 against 1.57) and
   reaches no goal W60 misses.
6. **Multi-Paxos (report only, 1,000 walks).** p is about 0.04 and MIXA and MIX10 each fail
   one common unit, but the test is underpowered there (W60 against itself fails that unit
   about 20% of the time), and `adaptive_p` computed its budget for 4,000 walks rather than
   1,000. MIXA is untested on the largest target.
7. **Scope.** The parameters were fitted to these 24 targets (on section 6's seeds), so a
   pass is not evidence for a 25th. `eval/reach.py`'s menu holds one weight vector per
   target; MIXA (two vectors and a fraction, built from 6,000 walks) needs a schema change
   to enter it. Plainly: MIXA qualifies as a menu candidate on these 24 targets, at 2.5×
   the walk cost per learner seed.
8. **Seed sensitivity.** L60 newly fails on buddy and ring with only the walk seeds changed
   (jitter draws unchanged).

Seeds used by the results review: 2,000,000-2,007,999 (W60 on locks).

## Next steps (Fable)

1. Pre-register a cost-normalized comparison: MIXA with one L_k and p_k reused over 40,000
   arm walks against W60 at 46,000; fix `adaptive_p`'s n for Multi-Paxos in that change.
2. Holdout: the frozen procedure on targets outside the 24 (Multi-Paxos at 4,000 walks,
   two new protocol-style specs).
3. Ship neither MIX10 nor pure L60; if MIXA is wired in, enable it only where the estimated
   weak-unit gain is significant (9 of 24 here).
