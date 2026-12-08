# tally-driver: the flaky target for shrink calibration

Builds `spock-testgen/flaky-target/DESIGN.md` rev 6 (project files): a two-counter store
(`specs/tally/tally.spock`, model `two_keys`, keys `A`, `B` mod 4; `incr`, `move`, `sum`)
driven by `k = 2` lanes through `harness::lanes`, with three seeded bugs that record when
they fire in a side channel no verdict reads.

- `race` (`src/race.rs`): a lock per key, free lanes, `bank`'s delays drawn afresh per run.
  `lost_incr` and `torn_move` fire when the OS overlaps them; `dropped_write` with `eps`
  per `incr`. The eval target.
- `dice` (`src/dice.rs`): lock-step rounds serialized by dice exactly as `sim/lanes_sim.py`'s
  `store_round`. Gate 4's conformance test of store, logs and `spock trace` against the
  simulator.

Shared code in `harness`: `lanes` (runner, clocks with issued counts, barrier line, trace
call, the lane signature read from `trace.json`'s `frontier`, truncation (b)),
`lane_shrink` (operations (b), (r), (d) under A0, A0k5, R5_1, A1nb, as
`sim/lanes_eval.py`), `lane_gate` (gate 2 for any lane target), `Rng`.

    SPOCK_BIN=... target/release/gates gate3 OUT            # 1,000 walks each mode
    SPOCK_BIN=... target/release/gates gate4 OUT 0.01       # then 0.2; scripts/gate4.py
    SPOCK_BIN=... target/release/tally_gate2 OUT            # crates/harness/scripts/lane_gate2.py
    SPOCK_BIN=... target/release/eval5a OUT N SHARD OF race # scripts/eval5a.py

Step 5a runs on GitHub (`.github/workflows/flaky.yml`), started by pushing a change to
`dispatch.json`; each shard prints its records to its log as `EVAL5A` lines.

## Results (spock e6d85be, `test-generation`)

Findings involve neither fuzztla, TLC nor Apalache.

**Gate 1** (`specs/tally/gate1/`). A multi-log divergence reports `differences`. When two
concurrent lines both mismatch, `outcome.line` names the first stuck head in log order, so
it depends on which lane is `l1`; the blocked heads over `frontier` equal the simulator's
blame on every one- and two-line round (51,072 cases, 0 disagree). The lane signature reads
the frontier; the simulator is unchanged.

**Gate 2** (`crates/harness/scripts/lane_gate2.py`; 400 reruns per program, 1 and 4
workers, on the 4-vCPU cloud container):

| target | lag-1 autocorrelation | 4 vs 1 worker, pooled | heterogeneity | deletions outside [0.5, 2] | gate |
|---|---|---|---|---|---|
| `bank`, `rfd0019` runner (`bank/results/gate2`) | 0.014 | -0.7 points | p = 0.0003 | 5 of 11 | fail |
| `bank`, `harness::lanes` (`bank/results/gate2-lanes`) | -0.022 | -0.9 points | p < 0.0001 | 4 of 12 | fail |
| `tally` `race`, untuned, `eps = 0.03` (`results/gate2`) | 0.022 | -2.2 points | p = 0.009 | 0 of 7 | fail |

On `bank`, 9 deletions across the two runs fell wholly outside [0.5, 2]. Four of them
deleted an `audit`, which changes no state (0.50 to 0.09, 0.58 to 0.23): those are timing
alone, 2 per run where the rule allows 1. The rest deleted a `deposit` that funded the
racing transfer (rates to 0), so they are state, not timing; the second runner's rule
(precede every blocked head) favours such inputs. `tally` has no guards and its 7
deletions stayed within [0.5, 2], but 8 of its 15 programs had no candidate (in 7 the hit's
only blocked head was its lane's first line), and a rerun had 1 of 7 outside, so the pass
is thin. Adjacent reruns are independent on both (lag-1 within 0.03), but 1-worker rates
moved up to 14 points per program between sessions. Single programs' rates move under
load: the committed `tally` failure (p = 0.009) depends on the test's form (a
homogeneity-of-shift test gives p = 0.23; `bank` fails both, 0.0087), but an interleaved
rerun fails it clearly on both (chi-square 224 and 238 on 15 df, pooled -4.4 and -6.6
points) with a 1-vs-1-worker control passing; the 4-worker arm oversubscribes the 4-vCPU
container. 5b's go/no-go: 21 of 50 failing walks fail 16 or more of 20 reruns.
Adversarial review (Fable, 4/5, failures and "5b off" stand):
`spock-testgen/flaky-target/fable-review-gate2.md` in the project files.

**Gate 3**: 0 of 1,000 correct-store runs fail in `race`, 0 of 1,000 in `dice`.

**Gate 4** (`results/gate4.md`): chi-square of 50 programs x 400 runs against the
simulator's exact rates, p = 0.27 at `eps = 0.01` (189.3 on 178 df) and 0.54 at
`eps = 0.2`; every run where a bug fired failed, and every failure had a firing.

**Shrinker check** (dice, cell C9, 40 originals): mean final length A0 3.8, A0k5 2.25,
R5_1 2.3 (simulator 4.5, 2.5, 2.5); runs 18, 31, 50 (19, 35, 56).

**Step 5a** (`results/eval5a/`, GitHub runs 47908470781 and 47909442500; 400 originals,
extended once to 800 because (b) had 6 discordant at 400, fewer than 15). Originals are
walks of 15 inputs per lane whose run failed with `incr`; 797 of 800 had a `lost_incr`
firing in that run. Truncated originals average 7.7 inputs.

| arm | mean final length | mean runs | drifted (of 797) | undetermined |
|---|---|---|---|---|
| A0 | 2.92 | 9.9 | 10 (1.25%) | 3 |
| A0k5 | 2.61 | 23.3 | 13 (1.63%) | 1 |
| R5_1 | 2.65 | 40.5 | 3 (0.38%) | 2 |

- (a) R5_1 - A0 length: -0.27, 95% interval [-0.37, -0.17]: passes.
- (a') A0k5 - A0: -0.31, [-0.40, -0.21] (read only if (b) does not reject).
- (b) 9 discordant originals, A0 alone drifted in 8, R5_1 alone in 1: one-sided sign test
  p = 0.020: rejects. Power at 800 from the observed discordance (1.1%, split 8:1): 0.67.

**Decision (Josh, Dec 8):** ship R5_1 as the lane shrink rule (`lane_shrink::Rule::DEFAULT`),
drop calibration, don't redo gate 2.

**Outcome under the confirmed rule:** (a) and (b) pass, so R5_1 (up to 5 tries, then 1 hit
in 5 confirmations of the truncated prefix) is adopted for lane runs. 5b does not run:
gate 2 failed on `bank`, which binds `tally`, and on `tally` itself (heterogeneity).
Calibration (A1nb) is recorded as not adopted; it is built (`Rule::A1nb`) but unmeasured on
threads. The untuned target is gentler than the simulator's cells: drift under A0 is 1.25%
here against 2.6-9.8% there, because the race fires in most runs of a walk that shows it.
