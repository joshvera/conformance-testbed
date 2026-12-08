# Learned walk weights on `shipper`

Implements gates 1-3 of the design in research report "Learned walk weights target
(design)" rev 6 (Bombadil item 8). The target is `specs/shipper/shipper.spock`: a WAL
group-commit log with a credit window and sequence generations. The rare event (`tick`
rolls the generation over, roll goal `f73aed248396`, strict goal `f73aee248396`) needs a
full log, a full window and an exhausted generation at once, and `ack` has an interior
optimum because draining the window ends the session.

- `lw.py arms` measures walk arms (d60, d300, s60 swarm, the reach.py weight sets,
  fixed vectors, learned vectors) over walk seeds 30000-33999.
- `lw.py learn` is the cross-entropy loop plus the Luce fit on (offered, taken) pairs
  of elite prefixes, with a 2-step prior so rarely offered actions are not pinned at the cap.
- `lw.py search` is the random-search control with the same walk budget.
- `summary.py` prints hits per arm and lists common goals the learned arms lose.
- `run_gate3.sh` reproduces `out/`.

Spock requirements: the batch walks (`check --walk-plans`, `--walk-brief`; spock
test-generation 9f6384c or later). The recorded run below used one call per walk (spock
19890ce + PR 89).

## Results (Dec 7; spock 19890ce + PR 89 change)

Roll goal per 1,000 steps on `small`, 4,000 walks per arm (`out/summary.txt`):

| Gate | Result |
|---|---|
| 1: D60, D300 ≤ 0.1%; S60 ≤ 3% per walk | pass: 0, 0, 2.45% |
| 2: no rare action | reach gate passes, but `tick` counts as rare: the actions-cover witness for `tick` is a stutter, which walks skip, so goal-path weights are inert (tick 12, rest 1) |
| 3a: median L60 ≥ 5× S60/D300/W60 | pass: 1.60 against 0.149, 0, 0 (10.8×) |
| 3a: median L60 ≥ 1.5× fills-heavy @60 | **fail**: 1.60 against 1.40 (1.15×) |
| 3b: ≥ 4/5 learner seeds beat random search median (0.279) | pass: 5/5 |
| 3c: L300 ≥ fills-heavy @300 + 20 points | **fail**: 57.9% against 50.2% (+7.7) |
| 3d: no common goal drops under 25% | pass |
| 4: calibration ≤ 7-15 ms per walk | fail with a call per walk (0.13 s); pass with the batch mode of spock PR 91 (1.2 ms/walk, 2,000 walks in 2.4 s) |

The hand arm (append 16, seal 16, ack 4) reaches 4.14 per 1,000 steps at 60 and 87% per
walk at 300. The learner keeps ack at 1-3, so it misses ack's interior optimum, which is
the reason the target exists. Gate 5 does not run.

## Correction and pre-registered rerun (Dec 8)

The recorded run's `luce_fit` enforced the cap by dividing by the largest weight. That is not
the cap-constrained maximum-likelihood fit the design specifies: `tick`, offered only in the
roll state and taken almost always there, set the scale and squeezed append, seal and ack
toward the floor (17 to 33 nats worse on the same data). Gate 3 Fable review:
`/mnt/project-files/research/reports/Learned walk weights gate 3 (Fable review).md`. The fit
now clips each MM step to the fixed box [1/16, 1], its first step centred in the box. Nothing
else changes: the 2-step prior, the loop, the cap, the arms and the bars.

The correction was found after the measurement seeds were seen, so the pass counts only on
seeds fixed now, before the run, and the run is reported whatever it shows:

- calibration (learner seed k): 100000 + 2000k
- random search (seed k): 120000 + 2000k
- measurement: 140000 to 143999
- command: `sh eval/targets/learned/run_gate3.sh out2 100000 120000 140000`
- the L300 clause uses the median over the 5 learner seeds; the report also gives each seed.
