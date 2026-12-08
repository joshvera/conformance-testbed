# Triage of the 22 clean raft-rs survivors

Dec 8, 2026. Commits: raft-rs tikv/raft-rs 975ce71 (vendored, with the #511 and #597 fixes),
spock joshvera/spock 7ee33c3, testbed off `claude/project-thread-3g3305` 6263c84. No
FuzzTLA, TLC, Apalache or generic checker is involved.

The infection audit (`eval/raftrs/results/audit-matrix`, run 47972472186) found 22 survivors
that 1,100 weighted walks (10 seeds x 10 walks on each of the 11 instances) never infect.
This note sorts each into equivalent, outside the model, or killable, and kills the killable
ones with aimed walks.

## Result

| Class | Mutants | Count |
|---|---|---|
| Killed by an aimed walk (strict trace divergence) | 257, 378, 384, 442 | 4 |
| Killed by an aimed walk, as a driver error | 364 | 1 |
| Needs an input the model does not have | 120 (storage error), 191, 360 (multi-entry proposal) | 3 |
| Equivalent in raft-rs | 016, 020, 167, 218, 265, 266, 317, 320, 375, 399, 440, 441 | 12 |
| Equivalent under the driver (synchronous pump, valid storage) | 018, 471 | 2 |

So 14 of 22 are equivalent; none of the 22 shows a missing feature in the model or a driver
blind spot, except 364's (below). The 5 aimed walks are in `cases.py`; each kills its target
and no other of the 22, and passes on clean code with every probe in every state
(`results.json`, `--all-cases`).

The walks did not find these because each needs a precise, multi-node setup: 4 to 6
deliveries in a chosen order, a restart or a demotion at a chosen point, and in two cases a
node whose commit index lags its log. Weighted random walks pick deliveries uniformly over
the network, so this is the "aiming" class (like 318/319), not width.

## Killed

- **257** (`election_elapsed <= election_timeout` in the lease check, raft.rs:1444). Only a
  node that never campaigns lets its elapsed count reach the timeout while it knows a leader,
  since a voter campaigns on that tick and resets it. Walk (`wide_conf`): n1 leads and
  demotes n3 to learner; n3 applies the demotion, n2 has the entry but not its commit; n3
  ticks 3 times; n2 campaigns. Clean n3 answers n2's pre-vote; the mutant ignores it.
- **364** (`m.from == INVALID_ID && m.from == self.id`, raft.rs:2242). A local read on a
  leader that has not committed in its term is postponed instead of dropped. Walk
  (`wide_restart`): elect n1, read on n1 before its empty entry commits. The driver cannot
  observe the postponed local read (the model's `Fwd.from` is a `Node`, raft-rs holds 0) and
  reports `DriverError("no node 0")`. Under the merged driver contract this is `Unmodelled`,
  which counts as a kill (Josh, Dec 7); this branch predates it.
- **378** (`m.commit <= last_commit && state == Leader`, raft.rs:2350). A leader that rejects
  a vote request carrying a higher commit index takes that commit. Walk (`wide_restart`): n1
  leads term 1 and commits index 1 with n3, which learns the commit; n2 has the entry but not
  the commit; n1 restarts; n2 wins term 2; n3 (still term 1) pre-votes at term 2 and n2
  rejects it. The mutant's n2 commits index 1.
- **384** (`state != Candidate && state == PreCandidate`, raft.rs:2361). A pre-candidate that
  commits a conf change by a vote response keeps campaigning instead of stepping down. Walk
  (`wide_conf`): n3 holds an unapplied conf change at index 2 and knows commit 1; n2 knows
  commit 2 and, restarted, has no leader, so it answers n3's pre-vote (rejecting it on
  priority) with commit 2. The mutant's n3 stays PreCandidate.
- **442** (`.all(|id| *id == self.id)` in `restore`, raft.rs:2767). Differs only for a
  snapshot whose configuration is the receiver alone (or excludes it, which the leader's
  progress tracker prevents). Walk (`wide_snap`): n1 removes n3, then itself (it stays leader:
  raft-rs finding 3 of the widening report), so its storage's configuration is {n2}; it
  compacts; n2 requests a snapshot. The mutant's n2 refuses it.

## Outside the model

- **120** (`e != SnapshotTemporarilyUnavailable`, raft.rs:711). MemStorage's `snapshot` errs
  only when a test sets `trigger_snap_unavailable`; the driver never does. Needs the
  unavailable-storage input (thread 5, "storage errors").
- **191** (`li + 1 - i` in `append_entry`, raft.rs:1138) and **360** (`last_index() - i + 1`
  for `pending_conf_index`, raft.rs:2211). Both equal the original for the first entry of a
  proposal (`i == 0`). The model's proposals are one entry each ("a proposal is one entry");
  a multi-entry `MsgPropose` kills both. Needs batched proposals (thread 5, "batching").

## Equivalent

Each argument names the fact that makes the two versions behave alike.

- **016** (`is_no_limit() && ents.is_empty()`, raft.rs:133). With a limit and no entries, the
  slow path sums 0 bytes and subtracts 0. Without a limit, `uncommitted_size` is always 0
  (`maybe_increase` returns before adding, `become_leader` zeroes it, nothing sets the limit
  later), so the slow path sets 0 again; only the return value differs, and it only selects a
  `warn!`.
- **018** (`size == uncommitted_size`, raft.rs:144) and **020** (`size >=`). At `size ==`
  both versions leave 0 and differ only in the return value (a `warn!`). 018 also subtracts
  when `size > uncommitted_size`, which underflows; that needs a leader handed committed
  entries past its tail that it did not count, which happens only when the application
  advances a Ready generated before the node became leader. The driver pumps each Ready to
  completion inside one input, so under the driver 018 is equivalent; 020 is equivalent in
  general.
- **167** (`state != Leader && !commit_to_current_term()`, raft.rs:980). The queue is
  non-empty only on a leader (`reset` clears it on every role change, only `step_leader`
  fills it), and both callers run after the leader committed in its term (`maybe_commit`
  succeeded at the current term; `step_leader`'s MsgReadIndex returned early otherwise).
- **218** (`state == Leader || lead_transferee.is_some()`, raft.rs:1216).
  `abort_leader_transfer` only sets `lead_transferee = None`; a non-leader's is always None
  (`reset` clears it on every role change), and a leader with None is unchanged.
- **265, 266** (MsgAppend/MsgHeartbeat/MsgSnapshot test, raft.rs:1494-1496). A higher-term
  message then makes the node a follower with no leader instead of `m.from`, but
  `step_follower` sets `leader_id = m.from` for all three kinds before anything reads it.
- **317** (`m.reject || m.log_term > 0`) and **320** (`m.log_term >= 0`, raft.rs:1745).
  Accepting responses carry `log_term` 0, so 317 differs from the original exactly where 320
  does: a rejection with `log_term` 0. A follower's rejection has `log_term` 0 only when its
  hint index is 0; the leader's `find_conflict_by_term(0, 0)` returns 0, which is the hint.
- **375** (`m.commit == 0 && m.commit_term == 0`, raft.rs:2346). `commit_info` aborts
  (`fatal!`) if the committed entry's term is missing, so a message has `commit_term` 0 iff
  `commit` is 0.
- **399** (MsgReadIndex arm deleted in `step_candidate`). The arm only logs; the default arm
  does nothing.
- **440, 441** (`become_follower(term - 1 | term * 1)` in `restore`, raft.rs:2750). Dead code:
  `restore` is called only from `handle_snapshot`, which only a follower reaches (a candidate
  becomes follower first).
- **471** (`hs.commit < committed && hs.commit > last_index()` in `load_state`, raft.rs:2958).
  The original aborts only on a hard state outside the log; the driver's MemStorage is always
  consistent, so neither version aborts. Killing it needs corrupt storage.

## Running

```
export SPOCK_BIN=.../spock   # joshvera/spock 7ee33c3
python3 eval/raftrs/aimed/cases.py               # cases.py -> cases.json
python3 eval/raftrs/aimed.py resolve             # clean code: selectors -> messages, all pass
python3 eval/raftrs/aimed.py check [--ids ...] [--all-cases]
```

A case is a list of inputs; `deliver`/`drop` steps name a message by some of its fields
(kind, from, to, index, commit, entries), and `resolve` replaces each with the one message of
the driver's network that matches, so `resolved.json` holds plain inputs. Replays are strict,
with every probe in every state (`AIMED_PROBES=0` turns probes off). The whole matrix
(22 mutants x 5 cases) takes 5 minutes.
