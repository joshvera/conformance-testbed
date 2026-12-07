# raft-rs: do the reached survivors change state at all?

Purpose: follow-up to `COVERAGE.md`. Of the mutants whose code the walks execute and the
default tier (D) still passes, sort out which ones never change raft-rs's state on those walks
(**not infected**) and which change state the driver's observation leaves out (**unobserved**).
Data: `eval/raftrs/infection.json`, one record per mutant.

Versions: tikv/raft-rs 975ce71 as vendored (with the #511 and #597 fixes); spock f1a3448, plus
`spock-walk-weight.patch` for weighted walks; testbed branch `claude/project-thread-txywa4`.

## Method

- `RaftRs::internal` (driver) renders everything the driver can read of the three nodes, field
  by field: term, vote, role, leader, transferee, read state, read-only queue, pending conf
  index, election elapsed, heartbeat elapsed, timeouts, promotable, uncommitted size, raft
  log (committed, applied, persisted, unstable), each node's full `Progress` map, votes,
  configuration, `MemStorage`'s hard state, conf state and entries, and every message in the
  network with all its protobuf fields. It reads public fields and a few accessors, never
  the `hard_state()`-style getters a mutant might replace. It leaves out
  `randomized_election_timeout`, which raft-rs draws at random.
- The `infection` test (`tests/coverage.rs`) drives D's walks without judging them (10 seeds x
  10 walks of 60 steps, every probe on a clone, the seen set). After every step and probe it
  hashes the observation and each internal field. The clean run is recorded once; a mutant run
  is compared with it state by state (by `seed/walk/step/probe`). Clean against clean: 102,076
  states, no difference.
- `infection.py` builds each mutant in a scratch tree (4 in parallel) and classes it. Each
  mutant runs on the walks that reach it: D's own (`uniform`) if they do, else the weighted
  walks (`--weight deliver=12 beat=3 propose=4 campaign=1 drop=1 transfer=1`). With
  `--explain` it dumps both runs in full at the first differing state.
  - `not_infected`: no field ever differs.
  - `unobserved`: some field differs; the observation never does.
  - `observed`: the observation differs (on weighted walks, which D never ran).
  - `stopped`: a walk input refused, a panic or a driver error.

```
python3 eval/raftrs/infection.py --config uniform=SPOCK --config weighted=PATCHED_SPOCK \
    --jobs 4 --explain        # about 20 minutes on 4 cores, 98 mutants
```

## Results

98 mutants: every counted mutant that D misses and whose code some walk runs (`COVERAGE.md`'s
`reached` and `walk_shape`).

| | not infected | unobserved | observed | stopped |
|---|---|---|---|---|
| A kills, reached by D's walks (53) | 43 | 7 | 0 | 3 (driver errors) |
| A kills, reached only by weighted walks (18) | 8 | 0 | 1 | 9 |
| A misses, reached by D's walks (23) | 20 | 3 | 0 | 0 |
| A misses, reached only by weighted walks (4) | 2 | 0 | 1 | 1 |

**The 53 that D's own walks reach.** 43 never change state on D's walks: the code runs, but
never with values where the mutant differs. Raft-rs's tests kill them from states the walks
don't produce. A wider observation would not catch these. 7 change state the observation
leaves out:

| mutant | change | first differing field (state) |
|---|---|---|
| raftrs-002 `is_no_limit` `==`→`!=` | uncommitted size counted | `N2.uncommitted_size` 0→1 (1/3/15, probe `propose n2`) |
| raftrs-049 `hard_state -> Default` | persisted hard state blank | `N1.store` hard state `term 1 vote 1` → empty (0/0/15) |
| raftrs-173 `commit_apply -> ()` | applied index not advanced | `N2.log.applied` 1→0 (1/9/50) |
| raftrs-174 `commit_apply_internal -> ()` | same | `N2.log.applied` 1→0 (1/9/50) |
| raftrs-187 `reset` `==`→`!=` | leader's own progress | `N1.prs[1].matched` 1→0 (1/9/49) |
| raftrs-196 `on_persist_entries` `&&`→`\|\|` | a node's own progress | `N3.prs[3]` matched 0→1, next_idx 1→2 (1/9/23) |
| raftrs-238 `campaign` `==`→`!=` | pre-vote message context | net: `MsgRequestPreVote` gains `context: CampaignPreElection` (0/0/0, probe `campaign n1`) |

The observation shows `prs` only on the leader and only for the other nodes, no `applied`, no
storage, no `uncommitted_size`, and only the message fields the model's `Msg` has. 3 more
(raftrs-094, 122, 418) make the driver fail (a message from node 0, a `MsgHup` sent): D
records these as `error`, which the rule does not count as a kill.

**The 18 reached only by weighted walks.** 10 would likely be killed by weighted D: 9 stop (a
walk input the model expects is refused, or raft-rs panics) and raftrs-332 sends a message
the model doesn't. 8 never change state (`maybe_commit_by_vote` 6, `handle_append_response`
2).

**Survivors raft-rs's tests also miss.** Of the hand-sorted "modelled, not reached":
raftrs-378 changes the observation and raftrs-386 panics on weighted walks, so neither is
equivalent. raftrs-114/115 drop `deprecated_priority` from messages, and raftrs-001 counts
the uncommitted size; both are unobserved.

## Caveats

- Not infected means not infected on these 100 walks, not equivalent.
- `stopped` and `observed` on weighted walks predict kills; the raft-rs thread's weighted
  rerun of D is the measurement.
- raftrs-481 (`reset_randomized_election_timeout -> ()`) only changes the left-out random
  timeout, so it reads as not infected by construction.
