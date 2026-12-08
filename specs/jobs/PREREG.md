# Job queue: quiescence evaluation, pre-registered

Written before any mutant exists (F0009, design note "Quiescence verdicts for silent
implementations", rev 2, §8). Committed before the mutants' commit; the mutants are written
by a separate agent from `BRIEF.md`, which says nothing about the spec, the harness or how
bugs are caught.

## Rig and arms

`specs/jobs/jobs.spock` model `small` (jobs a, b) for witnesses, `wide` (a, b, c) for walks.
`consensus::jobs::Worker` on a virtual clock; `crates/drivers/jobs`.

- **W (waits):** the worker's own steps (`start`, `finish`, `fail`, `retry`) are waited for;
  the rig certifies `Idle` when `Worker::step` returns nothing. Quiescence judged.
- **W0 (waits, no certificate):** the same, but the rig reports `Elapsed` where W reports
  `Idle`. Quiescence is never a failure. Separates conformance kills from quiescence kills
  under the same driving.
- **D (drives):** today's testbed style: the test gives the worker's steps and the rig
  forces them (`force_start`, ...). No waits.

All arms run strict probes of `enqueue(a)`, `enqueue(b)` (`enqueue(c)` too on `wide`).

## Runs per subject

- Witnesses: `spock check --cover actions` on `small` (5), each with worker seeds 0..20.
- Walks: `spock walk` on `wide`, 30 steps, walk seeds 0..20, worker seed = walk seed.

A subject is killed in an arm when any run fails. The kill's kind is recorded.

## Mutants

Four silent classes (the brief's S1–S4) and one livelock class (L1), one mutant each, plus
the clean worker.

## Bar

1. At least 3 of the 4 silent mutants killed in W with `Kind::Quiescent` and killed in
   neither W0 nor D.
2. 0 failures on the clean worker in every arm: 20 seeds × 5 witnesses + 20 walks per arm,
   and a separate 1,000-run clean check in W (worker seeds 0..100 × 5 witnesses + 500
   walks).
3. Inconclusive under 5% of waits in W on the clean worker.
4. L1 is an expected survivor in W (busy or passing, not quiescent). If W kills it, say how.

Below the bar on 1 or 2, the item closes as a negative result.

## Result v1 (859268e worker bugs, harness 9abde9c)

Below the bar: the item closes as a negative result for this harness. Raw lines:
[`results/v1.jsonl`](results/v1.jsonl) (20 witness seeds × 5 witnesses + 20 walks = 120 runs
per subject and arm).

| Subject | W | W0 | D |
|---|---|---|---|
| clean | 0 failed | 0 | 0 |
| S1 lost wakeup | survives | survives | survives |
| S2 retry not armed | **54/120 quiescent** | survives (159 inconclusive waits) | survives |
| S3 stops early | survives | survives | survives |
| S4 lost timer | survives | survives | survives |
| L1 fails forever | survives (159 busy waits) | survives | survives |

Bar 1: 1 of 4 (S2). Bars 2–4 hold: 0 clean failures, 0 inconclusive waits on the clean worker,
L1 busy.

Why, read from the bugs after the run:

- **S3 is not silent.** After a failure the worker ignores its queue until the retry timer
  fires, then works again. The model's fairness allows that delay (retry is a fair step too),
  so no implementation of the spec can be faulted for it: an equivalent mutant for this spec.
- **S1 and S4 are bugs of going idle, which the harness never let the system do.** S1's worker
  parks when it finds its queue empty and misses the next enqueue in the same tick; S4's
  worker drops a retry timer when a client re-enqueues a job in backoff, a request the worker
  refuses. The v1 harness waited on throwaway copies and only at the states the run itself
  reached. The run's own worker never parked, and no copy was waited on after a refused probe
  or a taken one.

## v2 (harness change made after v1, then frozen)

The harness change (`crates/harness/src/quiet.rs`):

1. A wait that ends idle without a step keeps its copy: the model can't tell it from the
   system before the wait, and a real system sits there between a client's inputs.
2. The harness waits after each probe too: after a refused probe (the model's state is the
   same, so the system owes the same) and after a taken probe (a state of the run like any
   other).

Run on the v1 bugs after the change, it kills S1 (13/120), S2 (85/120) and S4 (64/120), all
quiescent and none in W0 or D; clean 0 failures; 0 inconclusive clean waits
([`results/v1-exploratory.jsonl`](results/v1-exploratory.jsonl)). That is 3 of 4, but it was
fitted to these bugs, so it does not count.

The countable test is a fresh set of bugs on the frozen v2 harness:

- A second copy of the clean worker, `consensus::jobs_v2` (identical to 9abde9c's
  `consensus::jobs`), gets bugs from a new blind agent, given the same `BRIEF.md` with the file
  name changed and no sight of `consensus::jobs` or the v1 bugs.
- Arms, runs, seeds and bar as above, unchanged, with `MEASURE_SET=v2`. The measurement code
  only gains the v2 subjects.
- Bar 1 counts every bug the agent writes, including any that turns out equivalent, as S3 did.
- The 1,000-run clean check (bar 2) runs on the v2 harness.

## Result v2 (a22ea18 bugs, harness fa11923)

Raw lines: [`results/v2.jsonl`](results/v2.jsonl),
[`results/v2-clean-thousand.jsonl`](results/v2-clean-thousand.jsonl).

| Subject | W | W0 | D |
|---|---|---|---|
| clean | 0 failed | 0 | 0 |
| S1 `LostWakeup` | **13/120 quiescent** | survives | survives |
| S2 `RetryNotArmed` | **85/120 quiescent** | survives (728 inconclusive waits) | survives |
| S3 `StopsEarly` | survives | survives | survives |
| S4 `LostTimer` | **64/120 quiescent** | survives (97 inconclusive waits) | survives |
| L1 `NeverGivesUp` | survives (1,270 busy waits) | survives | survives |

1. **Met: 3 of 4** silent mutants killed in W, all `Quiescent`, none in W0 or D.
2. **Met:** 0 clean failures in every arm; the 1,000-run clean check in W fails 0 runs over
   19,616 waits.
3. **Met:** 0 inconclusive waits on the clean worker (0 of 1,596; 0 of 19,616).
4. **Met:** L1 survives as busy.

Caveat on independence: the v2 agent wrote the same bugs as the v1 agent. S1 coalesces wakeups
per tick, S2 skips the timer on the last allowed failure, and S4 drops the timer on a refused
re-enqueue in both sets, so with the same seeds the kill counts equal the exploratory v1 run's.
v2 shows the frozen harness catches these three shapes when written afresh; it is not evidence
about other shapes of silent bug. S3 is again a delay the model's fairness allows (equivalent
for this spec), so a bar of 3 of 4 was the most this brief could give.

## After review: v2.1 (harness after fa11923, spock b64ed03)

An adversarial review of v2 found that the waits at the run's own states were skipped when
an earlier run had seen the same observed state. Keeping an idle copy exists because equal
observed states may differ in what the system has armed, so that dedup contradicted it, and it
made kills depend on whether runs share their seen set (the review measured LostWakeup 13 per
run vs 2 shared). The harness now waits at every state each run visits; a `Quiescent`
failure's trigger is the test's last input (the run's, or the probe waited after), with the own
steps taken in the wait in the detail. Neither change was registered before v2, so v2 above
stands as the registered result; these are robustness reruns on the same v2 bugs, and every
result line now records the spock commit.

| Subject (v2 bugs) | W, seen per run | W, seen shared | W0 | D |
|---|---|---|---|---|
| clean | 0 | 0 | 0 | 0 |
| LostWakeup | 13/120 | 13/120 | survives | survives |
| RetryNotArmed | 85/120 | 81/120 | survives | survives |
| StopsEarly | survives | survives | survives | survives |
| LostTimer | 64/120 | 64/120 | survives | survives |
| NeverGivesUp | busy | busy | busy | survives |

Clean 1,000-run check: 0 failures over 20,701 waits, none inconclusive. Raw lines:
[`results/v2.1.jsonl`](results/v2.1.jsonl),
[`results/v2.1-shared-seen.jsonl`](results/v2.1-shared-seen.jsonl),
[`results/v2.1-clean-thousand.jsonl`](results/v2.1-clean-thousand.jsonl). The v1 and v2 lines
came from a spock built from 5bf75e1's tree before its commit; this model has no hidden
actions, so the review's rebuild of 5bf75e1 gave byte-identical v2 lines.

What the controls show and don't: W0 and D cannot fail on silence by construction (W0 never
fails an `Elapsed`, and D's forced steps bypass the worker's wakeups and timers). They show
that none of these bugs breaks a step of the model, so only the quiescence verdict sees them.
A hand-written drain-and-assert oracle would catch the same bugs; quiescence's claim is that it
derives that oracle from the model's fairness, with no per-target code. This target has no
hidden actions, so it does not exercise the environment closure, `Some`, or bar 3.
