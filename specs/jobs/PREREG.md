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
