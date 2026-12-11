# raft-rs: which surviving mutants did the default walks reach? (Gap 4)

Purpose: sort the mutants Spock's default tier (D, `eval/raftrs/RULE.md`) misses into
**unreached** (no walk executes the mutated code) and **reached** (some walk executes it, and D
still passes), for 60-step and 300-step walks, uniform and weighted. Proposed as Gap 4 in
`research/reports/raft-rs Spock gap proposals (Fable review).md`.

Versions: tikv/raft-rs 975ce71 as vendored (with the #511 and #597 fixes); spock
f1a3448 (the eval's), plus `eval/raftrs/spock-walk-weight.patch` for weighted walks; mutants
and kills from the committed `eval/runs/raftrs` and `eval/raftrs/arm_a.jsonl` (`score.py`).
Data: `eval/raftrs/coverage.json`, one record per mutant.

## Method

- The raftrs driver's tests are built with `-C instrument-coverage`. `coverage.py run` drives
  D's walks on the clean code, one process and LLVM profile per (config, seed): 10 seeds x 10
  walks, `spock walk` seed `seed * 10^6 + k`, every input probed on a clone in every state,
  with the per-seed seen set, as `harness::replay` does.
- Two drivers of the same walks. `--judged` runs the eval test itself (mutant mode, no
  families), with every probe checked by `spock trace`. The default runs `tests/coverage.rs`,
  which applies the same inputs and probes and checks nothing. At 60 steps the two give the
  same coverage on every region (all 100 judged walks pass), and the unjudged run takes
  seconds instead of 30 minutes; a judged 300-step walk takes about 10 minutes, so 300-step
  and weighted configs use the unjudged runner.
- A mutant is read at its `line:col`: the innermost code region holding it; for a token no
  region covers (a body's first `let`), the region ending just before it; for a deleted match
  arm, the arm's body; for `&&`/`||`, the most any operand of its condition ran, since the
  operator runs whenever the first operand does.
- **Check:** each of the 156 mutants D kills reads as reached in every config. A walk's inputs
  come from the model, so a mutant can change a walk only after executing its code.
- Weighted: `--weight deliver=12 beat=3 propose=4 campaign=1 drop=1 transfer=1` (the raft-rs
  thread's rerun). `start0`: one walk of 0 steps, so the initial state and its probes only.

## Results

| walks | raft.rs lines | regions | D kills reached | A kills, D misses: reached | A and D miss: reached |
|---|---|---|---|---|---|
| uniform, 60 steps (D's own) | 866/1859 (47%) | 1223/2563 | 156/156 | 53/238 | 23/57 |
| uniform, 300 steps | 1053/1859 (57%) | 1353/2563 | 156/156 | 71/238 | 27/57 |
| weighted, 60 steps | 1061/1859 (57%) | 1368/2563 | 156/156 | 71/238 | 27/57 |
| weighted, 300 steps | 1062/1859 (57%) | 1369/2563 | 156/156 | 71/238 | 27/57 |
| start0 (initial state only) | 304/1859 | 402/2563 | 34/156 | 20/238 | 12/57 |

Reach saturates: 300-step uniform walks, 60-step weighted walks and 300-step weighted walks
reach exactly the same mutants. What the model and driver can drive, both fixes reach.

The 238 mutants raft-rs's tests kill and D misses (`class` in the JSON):

- **Unreached by every config: 167.** Code the model or driver never drives (grouped by
  function and line): snapshots and
  restore 28, read index 29, ticks and timeouts 24, conf changes 21, append batching,
  inflight and size limits 17, group commit 16, uncommitted-size limit 14, load_state 7,
  check_quorum and leases 6, messages the driver never steps (`MsgBeat`, since `beat` calls
  `ping`; `MsgUnreachable`) 5. Fixing these needs a wider model or driver, not other walks.
- **Reached only by longer or weighted walks: 18** (`walk_shape`): `maybe_commit_by_vote` 10,
  `handle_append_response` 3, `has_unapplied_conf_changes` 2, `handle_heartbeat_response`,
  `step_follower` (MsgTimeoutNow arm), `send_timeout_now` 1 each. These are the walk-shape
  gap: the raft-rs thread's weighted rerun says whether reaching them is enough to kill them.
- **Reached by D's own walks, not killed: 53** (`reached`). Either the mutated code never ran
  with values that change its result, or it changed state the driver doesn't observe or the
  model doesn't constrain. 20 of them run already from the initial state (`start0`), such as
  `hard_state -> Default`, `commit_apply -> ()` and `post_conf_change`. Coverage can't tell
  these two causes apart.

So the Fable review's "up to 73 in modelled functions" is 71 reached mutants, of which 18
need different walks and 53 are not a walk-reach problem at all.

The 57 that A and D both miss, against the hand sort in `survivors.json`:

- `equivalent_or_log_only` (15): all reached (14 at 60 steps, raftrs-398 with longer walks),
  as expected of equivalent mutants.
- `modelled_not_reached` (7): **4 are reached by D's own 60-step walks** (raftrs-265, 266,
  317, 375), so "not reached" was wrong for them; the other 3 (320, 378, 386) are reached by
  300-step or weighted walks. All 7 are reached by the wider walk configs.
- `outside_cheap` (22): 3 reached (raftrs-001 `is_no_limit -> false`, 016, 333), 19 not.
- `outside_expensive` (13): 2 reached (raftrs-040, 198), 11 not.

## Reproduce

```
RUSTFLAGS="-C instrument-coverage" cargo test --release -p raftrs-driver \
    --test coverage --test eval --no-run          # note the two binaries
python3 eval/raftrs/score.py --json /tmp/rows.json
SPOCK_BIN=... python3 eval/raftrs/coverage.py run --bin COVERAGE_BIN --out DIR/uniform
SPOCK_BIN=... python3 eval/raftrs/coverage.py run --bin EVAL_BIN --judged --steps 60 --out DIR/judged
SPOCK_BIN=PATCHED SPOCK_WALK_ARGS="--weight deliver=12 ..." \
    python3 eval/raftrs/coverage.py run --bin COVERAGE_BIN --out DIR/weighted
python3 eval/raftrs/coverage.py report --rows /tmp/rows.json --json eval/raftrs/coverage.json \
    --out judged=DIR/judged uniform=DIR/uniform weighted=DIR/weighted start=DIR/start
```

`llvm-profdata` and `llvm-cov` come from rustup's `llvm-tools` component. An unjudged 60-step
config runs in about 7 seconds on 4 cores; the judged one takes about 30 minutes.

## Not done

Splitting the 53 reached mutants into "never infected" and "infected but unobserved" needs a
state diff, not coverage: replay D's walks on each mutant and compare raft-rs's full internal
state (hard state, log, progress) with the clean run's at each step.
