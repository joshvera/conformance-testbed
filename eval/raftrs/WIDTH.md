# raft-rs: width, not aiming? (pre-registered)

Committed before any change below is built or run. Nothing in this file changes after a
result is seen; amendments go below the line, dated, with the reason.

## Question

The review `research/reports/Covering the raft-rs residue (Fable review).md` claims that of
the 165 mutants raft-rs's tests kill and the default tier misses on model `wide` with
weighted walks (`results/wide/kills.json`, 7dc9b83), about 156 are the width of the model,
driver and its one fixed `Config`, and only 2 (raftrs-318/319) need aimed values. This
experiment tests that claim on its cheapest three widenings.

## Changes (all on `wide`, driver and model together)

1. **Observation.** The driver also reports, and the model also has: each node's applied
   index, each node's own progress entry, and each node's persisted hard state.
   **Rule:** a driver error on a mutant that the clean code never raises on the same walk is
   reported as a kill in a separate column (`D+err`). `D` keeps today's rule.
2. **Restart.** An input `restart(n)`: the driver rebuilds node n from its `MemStorage`
   (hard state, entries, conf state), dropping all volatile state; the model resets the
   node's volatile state from its persisted fields.
3. **Config matrix.** The driver's `Config` comes from the model's constants. D walks several
   instances: today's `wide`, one with `FORWARD` on (proposal forwarding enabled), one with
   `check_quorum` different from `pre_vote`, one with `skip_bcast_commit` on. Each walks the
   same seeds and budget split evenly, so the matrix costs D no more walks than `wide`
   alone.

Walks: weighted as on `wide` (`deliver=12 beat=3 propose=4 tick=4 campaign=1 drop=1
transfer=1`, plus `restart=1`), 10 seeds x 10 walks, 60 steps, strict, every input probed.

## Pre-registered list (20)

049, 173, 174, 196 (observation); 094, 122, 418 (driver errors); 417, 108, 274, 461
(config); 452, 453, 470, 472, 473, 474, 475, 476, 477 (restart, `load_state`).

## Decision

- **The claim survives** if at least 14 of the 20 die under `D+err`.
- **It is falsified** if fewer than 14 die: then width is not enough, and values matter
  inside the widened space.
- Reported also: kills under `D` alone, the other 145 of the 165 (collateral kills), and
  any old `wide` kill lost (a regression).

## Step 0, run first, no new code

Infection (`eval/raftrs/infection.py`, ported to `wide` and weighted walks) on the 27
never-infected mutants (041 108 139 166 191 274 305 307 309 310 318 319 326 327 334 381 382
383 384 387 388 417 449 450 452 453 461) with 1,000 weighted walks (100 seeds x 10). More than 5 infected
falsifies the review's ceiling of about 2 for implementation-coverage-guided walks.

---

## Amendment, 2026-12-07, before any mutant result

What was built differs from "Changes" above in three ways, fixed before the run:

- **Observation** uses the driver's views (`harness::views`, `RAFTRS_VIEWS=1`, from the
  observability thread, merged at 6dd4efe): storage hard state and log, applied index, a
  leader's own progress entry, and the message fields; each must equal `observe()`. The
  model gains no fields. A follower's own progress entry is not in any view, so 196 is
  expected to survive this change.
- **Instances.** `restart` is an input of every instance, so the first instance is
  `wide_restart` (`wide` plus restart), not `wide` itself. The other three derive from it:
  `wide_forward`, `wide_no_pre_vote` (pre_vote off, check_quorum on), `wide_skip_bcast`.
  The 10 seeds go round-robin: seed i walks instance i mod 4.
- **Model fixes found by the clean check** (40 seeds x 10 walks per instance, weighted with
  `restart=1`, views on, no divergence after the fixes, f98e2f3): a forwarded proposal the
  leader drops is consumed, not refused (driver); a leader applies the uncommitted limit to
  forwarded proposals too (model); `should_bcast_commit` holds while the index before the
  leader's empty entry is unapplied (model, raft-rs `pending_conf_index`).

Scoring as pre-registered: `D` = a failing verdict or panic in the first 10 walks of a seed;
`D+err` also counts an `error` outcome whose message starts `driver error`, since every clean
walk on these seeds passed. Run: every mutant through `.github/workflows/raftrs.yml`
(dispatch.json `env`), so collateral kills and regressions come from the same run.

## Result, 2026-12-07

Run 47749675148 at 83cf941 (testbed), spock a058ad7 plus `spock-walk-weight.patch`, raft-rs
tikv/raft-rs 975ce71 (vendored, with the #511/#597 fixes). Every mutant: 487 finished, 4
crashed, 11 unviable, 1 unapplied. Data: `results/width/` (runs, `scored.json`, `score.txt`),
scored by `width.py`.

**The claim survives: 19 of 20 die under `D+err` (bar 14), 15 under `D`.**

| group | pre-registered | `D` | `D+err` |
|---|---|---|---|
| observation | 049 173 174 196 | 049 173 174 | same |
| driver errors | 094 122 418 | none | all 3 |
| config | 417 108 274 461 | 108 274 461 | all 4 (417 by a driver error) |
| restart | 452 453 470 472–477 | all 9 | all 9 |

- 196 survives, as the amendment predicted: no view holds a follower's own progress entry,
  and none can, since the model has no counterpart for it (a view checks a second copy of a
  model field). Killing it needs the model widened, not a new view.
- Collateral: of the other 145 A-only mutants, 3 die (457, 458, 460 in `has_pending_conf`,
  reached through `wide_skip_bcast`). The other 142 stay: the widenings were aimed at the 20.
- Regressions: none. `D` kills 253 of 451 counted (`wide`: 233), `D+err` 257.
- New `D` kills raft-rs's tests miss: 114 and 115 (`RaftCore::send`, line 690), killed by a
  view disagreeing with the observed network.

Reading: on these 20 the residue was width. The 142 left are mostly code no instance reaches
yet (snapshots, read index, conf changes, group commit; see COVERAGE.md); this run does not
test them.

## Step 0 result, 2026-12-07

**1 of 27 infected (bar: more than 5). The review's ceiling for option 1 stands.**

Weighted walks on unchanged `wide`, 100 seeds x 10 walks of 60 steps, every input probed,
`RaftRs::internal()` hashed after every step and probe and compared with the clean run
(`infection.py --seeds 100`, spock a058ad7 plus the weight patch, testbed 7c371c5). Only
raftrs-326 (`handle_heartbeat_response`, `&&` to `||`) changes internal state: at seed 0,
walk 0, step 21 the leader frees a progress entry's inflights it should keep
(`Inflights { start: 1, count: 1 }` clean, `{ start: 0, count: 2 }` mutant). The model has no
inflight window, so no view can carry it: it is unobserved, and killing it needs width. The other 26 never infect in 1,000
walks: reaching their lines on `wide` is not enough, which is the width reading again.

Positive control: raftrs-049 infects at the first steps (storage hard state), as expected.
Data: `results/width/step0.json`. 12 mutants (041 to 319) came from a run that the machine
restart cut off after its log line and before its JSON; their result is that log line.

A first attempt reported 14 of 15 infected, all with the same diff. Cause: `infection.py`
copied scratch trees with source mtimes into kept `target/` directories, so cargo reused a
mutant's raft-rs build as the clean binary. Fixed in 7c371c5; the committed
`infection.json` (fresh trees) is not affected, and a rerun matched it class for class.
