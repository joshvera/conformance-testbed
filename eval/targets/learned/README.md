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

### Rerun result (spock defca46, out2/)

Gate 3 passes every clause: median L60 3.27 roll hits per 1,000 steps, 2.63× fills-heavy at 60
steps (bar 1.5×) and 19× S60 (D300, W60 0); 5 of 5 learner seeds beat random search's
median (0.087); median L300 85.2% against fills-heavy's 49.8% (+35.4 points, worst seed
+27.0); no common goal falls under 25%. Gate 4 passes: 2,000 calibration walks take 17.2 s
on one core (8.6 ms a walk, full lines; brief lines alone 1.7 ms).

## Section 6 (no-regress on 24 decided targets; `s6/REPORT.txt`)

GitHub run 47975032308 (`.github/workflows/learned.yml`), spock defca46, 4,000 walks per
arm, 5 learner seeds per target. **L60 does not enter the menu**: units fail on 8 of 24
decided targets, and the predictions fail on 5 (the rule allows 0 and 1).

- Failing units are common goals that lose 5 to 30% (3 or more of 5 seeds), nearly all on
  abort or drain paths the fit gives weight 1: two_phase `rm_choose_to_abort` 822 → 587–690
  and `tm_abort`/`rm_rcv_abort` ~2,000 → 1,560–1,750; Raft `grant_vote` conditions 3,006 →
  2,087–2,945; lsm `snap` 3,970 → 3,315–3,669; admit `call_ok` 3,987 → 2,937–3,569; Paxos
  `phase2b`; abp `snd_ack` guard; inbox `poll_fails`.
- The weakest goals rise on most targets: lsm put/del else branch 166 → 648–824; admit deep
  hedge 266 → 716–980; abp 1,313 → 2,652–3,598; inbox 1,524 → 3,579–3,864; kvs 2,254 →
  3,292–3,362; Paxos 64 → 80–114; Raft below-floor walks 44 → 63–241.
- Predictions: kvs passes (inverse's worst goal 1,115 under inverse, 3,795–3,973 under L60).
  abp and inbox beat inverse by far but fail non-inferiority. Paxos passes. admit deep passes.
  Raft's weakest goal (1 to 2 hits) cannot pass the ratio bound. two_phase
  `rm_choose_to_abort` loses 4 to 6 points (prediction +10). lsm's negative control fails
  (no below-floor goals; its weak goals rise 4×).
- The allowance check (sample A against B, one comparison) fails 3 common units (admit 1,
  lsm 2). The 3-of-5 rule is a different statistic, and the L60 failures are larger and
  consistent across seeds, so this does not change the verdict; it does mean the single
  A-against-B check is not the calibration the design says it is.
- Multi-Paxos is sampled, not decided: it cannot change this verdict. Its calibration costs
  about 135 ms a walk in full lines (27 s per 200 walks in one process), so gate 4 fails there alone.
- Multi-Paxos (1,000 walks per arm, reported only): the same pattern. 4 common units fail
  (`handle_commit_notice` condition 566 → 222–324; `handle_prepare` writes 875 → 626–679),
  with `become_leader` and `handle_commit_notice` learned at 1. At 1,000 walks the single
  A-against-B check fails 21 units, so that check is noise at this size.
