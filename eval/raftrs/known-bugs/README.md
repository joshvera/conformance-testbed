# raft-rs known bugs from ReFlex: scope check

Eight raft-rs bugs found by [ReFlex][reflex] (MIT license, copy at
[`findings/raftrs/REFLEX-LICENSE`](../../../findings/raftrs/REFLEX-LICENSE)), ported as witnesses in
[`findings/raftrs/`](../../../findings/raftrs/README.md). Every witness reproduces on the unmodified
upstream pin, so each is a known answer. This file asks, for each one, whether a generated walk of
`specs/raftrs/raftrs.spock` driven through `crates/drivers/raftrs` against `vendor/raft-rs` could reach the
schedule, and whether the oracle would flag it. No ReFlex code is used. The scope table below is the
read-only scope check; "Results" after it is what ran on GitHub-hosted runners.

## Verdict rule

- **In scope:** the model has every input the schedule needs, the driver can drive them, and the oracle
  flags the failure.
- **Partially:** the pieces exist, but something masks or blinds them (a guard, a vendor patch, a missing
  invariant).
- **Out of scope:** the schedule needs an input or an instance that does not exist.

Every reason gives the schedule and the oracle as separate clauses. The oracle for an abort is the panic
verdict (`crates/harness/src/eval.rs:211`, caught at `eval.rs:270-300`, and a kill by `Outcome::kills`,
`eval.rs:221`). Panics are always observable, so the oracle clause only decides a verdict when the failure
is a safety violation. Models and weights below are those of `eval/raftrs/dispatch.json`.

## Scope table

| Target | ReFlex finding | Kind | Witness test | In scope | Reason | Detection | Widening needed |
|---|---|---|---|---|---|---|---|
| R-01 | [Finding 9][f9] | safety (stale read) | [`r01_delayed_echo_releases_a_read_below_the_prior_quorum_commit`](../../../findings/raftrs/tests/reflex_safety.rs) | Partially | Schedule: reachable. `read` takes contexts `0..=MAX_CTX` with `MAX_CTX = 2`, so reuse is built in (`raftrs.spock:2238-2241`, `2685`). The model queues, acks and advances by context alone, as raft-rs does (`add_request` `:1125`, `read_ack` `:1261`, `advance` `:1255`), and the network is a set, so a late heartbeat echo can be held and delivered after a term change (`next` `:2449-2461`, `deliver` `:2429`). It takes about 25 inputs in a set order (read X, hold one echo, depose the leader without ticking it, read Y, read X again, deliver the echo). That is aimed-walk size, not random-walk size. `wide_restart` reaches it; `wide_lease` does not (`READ_LEASE`). Oracle: blind. The model reproduces the bug, so model and driver agree on the ReadStates, and the only invariants are `election_safety`, `committed_agree` and `commit_in_log` (`:2694`). Nothing compares a ReadState's index with the commit index when the read was requested. The harness does fail a run when an invariant breaks on the matched behavior (`harness/src/lib.rs:574`, `1370`), so an invariant would count. Since issue 59 `wide_read` has one (`read_commit`, `read_commit_unique`; see Gap closures), so the "Nothing compares" above describes the models before it. | detected only with the effect-handler invariant `read_commit` on an aimed schedule (line 6); generated walks missed it | Closed with an effect handler on the Ready projection, without widening the model: `Application::request` records the highest commit of any node as a ghost floor, and the `read_commit` invariant checks every ReadState against it. Red: `r01_delayed_echo`. Green: `r01_reuse_after_completion`. |
| R-02 | [Finding 1][f1] | panic | [`r02_restart_with_applied_ahead_of_durable_commit`](../../../findings/raftrs/tests/reflex_panics.rs) | In scope (issue 56) | Schedule: reachable in `wide_persist`. Its `Disk` keeps a durable cut that only `persist` advances, and each input that changes MemStorage caches one write; `crash(n, k)` restarts n from the cut and the first k cached writes, keeping `applied` (`restart(n)` is the crash that keeps every write). A leader that applies before it persists (`set_apply_limit`) and crashes keeping the write of commit 2 but not that of commit 3 restarts with log 1..=3, stored commit 2 and applied 3. The model's node waits until its commit reaches its applied index (`after`, applied never goes back); raft-rs aborts on the first Ready it advances (`raft_log.rs:322-336`). This is a contract hazard, not an undocumented bug: `vendor/raft-rs/src/lib.rs:304-309` says raft-rs does not persist the commit before entries are applied, and tells the application to persist the commit with what it applies, or to clamp the commit to `max(commit, applied)` after a restart. The red control's application does neither (it keeps `applied` durable at once while its raft writes wait for `persist`). The model assumes the ConfState and `applied` are durable together, and its waiting node is a model choice; it does not model the clamp. The driver records each write at an input's end, makes the newest one durable at `on_persist_ready`, and rebuilds a MemStorage from the kept write, with the live ConfState (what the application applied). `max_apply_unpersisted_log_limit` stays 0 in the Config: `Raft::new` ends in `become_follower`, which zeroes it (`raft.rs:400`, `:1250`), so only `set_apply_limit` on a leader makes it count. Oracle: the panic verdict. | aimed: `r02_crash_with_applied_above_stored_commit` (red on the vendor) and `r02_control_every_write_kept` (green), and crash-free `r02_lowered_limit_keeps_applied` (lowering the limit leaves applied at 3; the pre-56 `after()` rolled it back to 1); unaimed: `walks_reach_crash_states` (`ci/durable_cut.sh`) | Done for the schedule (issue 56). `wide_persist` runs in the `durable-cut` job of `findings.yml` with `persist`, `set_apply_limit` and `crash` weights, not in `dispatch.json`'s legacy-pinned matrix. |
| R-03 | [Finding 2][f2] | panic | [`r03_empty_read_index_after_current_term_commit`](../../../findings/raftrs/tests/reflex_panics.rs) | In scope in `wide_local` (issue 57) | Schedule (before issue 57): needed a `MsgReadIndex` with no entries stepped at a leader that has committed in its term. `read` always calls `RawNode::read_index`, which attaches one entry (`lib.rs:1557-1563`), and context 0 is an empty entry, not an absent one (`ctx_bytes` `lib.rs:472`). `deliver` only replays messages raft-rs emitted (`lib.rs:1901-1917`), and a forwarded read carries its entry. The model's `Msg` has no entry count for reads (`:2238`, `follower_read` `:1218`). Oracle: would work (panic verdict). The vendor still indexes `entries[0]` (`raft.rs:1025` in `handle_read_index`, the committed arm at `2266`, `2579`, `3041`; the 10 lines the `test-drop-empty-read-index` guard adds are counted). Now `read_entries(n, k, c)` steps it at a leader (`raftrs.spock`, `next_local`), and `Driver::read_entries` builds the message and calls `rn.step`. The aimed schedule is [`r03_empty_read_index_after_current_term_commit`](../../../crates/drivers/raftrs/tests/known_bugs.rs): elect n1, commit its first entry, step a read with no entry (11 inputs). | aimed: red on the vendored build (index-out-of-bounds panic in `handle_read_index`, `raft.rs:1025` on this vendor), green with `test-drop-empty-read-index`. Generated walks: only with probes (see below) | Done: model inputs `read_entries` (k = 0, 1, 2) and `propose_entries` (k = 0, 1, 2) for a leader, model `wide_local`, driver hooks, and the `test-drop-empty-read-index` build. Still open from issue 57: a follower that forwards a bare read, a lease leader's zero-entry `MsgReadIndexResp`, a response of wrong arity or sender, and multi-byte contexts (all need an entry count in `Msg`).
| R-04 | [Finding 3][f3] | panic | [`r04_lower_priority_pre_vote_rejected_at_term_zero`](../../../findings/raftrs/tests/reflex_panics.rs) | Partially | Schedule: reachable in about four inputs by default walks. `small` sets priorities 2, 2, 1 and pre-vote on (`:2675-2677`), so n3 ticks to its timeout, pre-votes at term 0, and n1 or n2 refuse on priority (`tick` `:2191`, `handle_vote` `:1901-1915`); every instance but `wide_no_pre_vote` runs this. Oracle: a panic would be flagged, but the vendored tree has #511 fixed (`raft.rs:646-669`, `term0_prevote_reject`), and the model follows the fix (`step`, `:2005-2011`). Nothing fires on the vendored build. | detected with the test-only `test-issue-511` seed (walks 0 to 8 in 11 of 12 models); clean on the fixed code | Closed with a `Transport` effect handler on the Ready projection, without widening the model or the driver: `pre_vote_response` keeps the term-0 exception for a rejected pre-vote under `Fixed` and drops it under `Seed`. Red: the seeded build (`test-issue-511`). Green: the default build. |
| R-05 | [Finding 5][f5], [Finding 6][f6] | panic / wedge | [`c3_leader_removes_itself`](../../../findings/raftrs/tests/c3_leader_removes_itself.rs), [`r05_removed_leader_commits_the_already_persisted_suffix`](../../../findings/raftrs/tests/reflex_panics.rs) | In scope | Schedule: reachable in `wide_conf` and the instances built on it (`wide_snap`, `wide_group`, `wide_async`), which `dispatch.json` runs. `propose_cc` takes a leader's own removal in any instance (`:2169`), and the model keeps the removed node leader (`apply_conf` `:1351-1378`, as raft-rs does); the aimed case `442-snapshot-conf-is-receiver` already drives n1 to remove n3 and then itself on clean `wide_snap` (`cases.py` on the aimed branch, see below). Finding 6 also needs a suffix proposal while the removal is uncommitted, which the size limit refuses (`takes` `:1722-1726`), so it needs an instance without the limit (the ones above); then the removal's ack before the suffix's acks: all `deliver` choices in sync mode. Finding 5 is c3's schedule. Random walks need `propose_cc` to pick the leader's own removal and then the deliveries in order, so detection may need many walks. Oracle: panic verdict. The model deliberately does not panic: `persist` is a no-op for a non-member (`:1433-1436`) and `maybe_commit` has no member check (`:1095`). The unwraps are in the vendor (`raft.rs:963`, `1164`). c3 came out of walks of this model (`findings/raftrs/README.md`, row 3). | detected by normal walks: the `raft.rs:966` unwrap, first at walk 60 | None. |
| R-07 | [Finding 7][f7] | panic | [`r07_former_leader_steps_down_before_applying_its_removal`](../../../findings/raftrs/tests/reflex_panics.rs), [`c2_unpromotable_campaign`](../../../findings/raftrs/tests/c2_unpromotable_campaign.rs) | Partially | Schedule: masked on both sides. `campaign` requires the node to be a member or a leader (`raftrs.spock:2144`), and the driver refuses it with "the model keeps it from campaigning" (`lib.rs:1509-1521`). The other routes are gated as raft-rs gates them: `tick` on `promotable` (`:2191`, `raft.rs:1192`) and `MsgTimeoutNow` (`:1955`, `raft.rs:2525`). With the guard lifted, the removed node must be n1 or n2: the voters refuse n3's pre-vote on priority (`handle_vote` `:1901-1907`, priorities 2, 2, 1). The schedule: n1 removes n2, n2 applies it as a follower, n1 and n3 restart (a node with no leader is outside the lease check at `step` `:2013-2019`, which a leader or a follower that knows one is in), then `campaign(n2)` and both votes; about 20 inputs. Oracle: panic verdict; the vendor `hup` still has no `promotable` check (`raft.rs:1632-1650`) and `become_leader` unwraps (`raft.rs:1343`). | detected only with the guard challenged: `campaign_guard` at line 2 and the abort at `raft.rs:1345` on an aimed schedule; generated walks missed it | Closed with an effect handler on the Ready projection, without widening the model. The member check in `campaign` (`raftrs.spock:2144`, `Driver::campaign`) stays in the walks: lifting it in the model needs etcd's promotable semantics there and changes every walk. The aimed test lifts it in the driver only (`test-removed-campaign`), and `Application::campaign` states the contract that a non-promotable node never starts an election. Red: `r07_removed_campaign`. Green: a fresh member's campaign passes both oracles. |
| R-08 | [Finding 8][f8] | panic | [`r08_campaign_between_snapshot_persistence_and_apply`](../../../findings/raftrs/tests/reflex_panics.rs) | Yes, in `wide_snap_async` | The model `wide_snap_async` (`wide_snap` plus `apply_entries`) and driver `Instance::SnapAsync` have both halves: a snapshot persisted while the applied index is behind it. The model's `hup` reads only the committed entries past `applied`, which a restored log holds as Gone, so the campaign proceeds. The comment on `Raft::hup` covers only a pending (unstable) snapshot; the model extends its reasoning (the snapshot carries the configuration) to the persisted, unapplied one, and that extension is the model's claim, not raft-rs's statement. The vendor scan still starts below the first index and is fatal on the error (`raft.rs:1706`). | Aimed `r08_campaign_between_snapshot_persistence_and_apply` (`known_bugs.rs`): model enables the campaign, vendor aborts (known-bug abort); green with `test-tolerate-compacted-scan` and after `apply_entries`. Generated walks: `tests/snapshot_apply.rs`, hosted `snapshot_apply=walks`. | Done (issue 58). |
| F10 | [Finding 10][f10] | safety (learner applies a different entry) | [`f10_lost_term_leaves_the_learner_applying_a_different_command`](../../../findings/raftrs/tests/reflex_safety.rs) | Out of scope | Schedule: three missing pieces. (1) A crash that loses unfsynced writes (since issue 56, `wide_persist`'s `crash` on the effect-syntax model; what follows describes the legacy-pinned jobs): `restart` reads back whatever MemStorage holds (`:2227`, `lib.rs:1440-1470`), including the Ready the application wrote but had not persisted, so the new term survives every restart. (2) A single voter plus a learner under asynchronous persist: reachable in `wide_persist` by two simple conf changes (`AddLearner(n2)`, `Remove(n3)`), each taken when nothing is uncommitted (`takes` `:1722-1726`), but `wide_persist` is outside `dispatch.json`'s `RAFTRS_MODELS` and has no `persist` weight. (3) The model can elect a lone voter (`campaign` `:1569-1581`) and sends a leader's messages before persist, as raft-rs does (`settled` `:2117-2130`). Oracle: weak. Proposals are all `Prop` and the driver proposes `b"x"` (`lib.rs:375`, `1543`), so X and Y are equal entries and `committed_agree` (`:2650`) sees a difference only if one of them is a conf change or an entry `checked` turned into `Empty` (`Data`, `:118`). | out of scope, not run | Model `Disk` keeps a durable cut written only by `persist`, and `restart` loads it. The driver copies MemStorage at `on_persist_ready` and restarts from the copy. Raises the hit rate rather than being strictly needed: `Prop` carries a payload (the driver proposes distinct bytes) so `committed_agree` sees X differ from Y. Add `wide_persist` to `RAFTRS_MODELS` with a `persist` weight. |

## Results

All runs are hosted (`findings.yml`, workflow_dispatch on `codex/raftrs-detect`). Generated walks are the
default `dispatch.json` weights, 60 steps, strict, no probes, on the Vrai spock pinned in the workflow, 1500
walks per model over the twelve instances (the eleven of `RAFTRS_MODELS` plus `wide_persist`). A panic aborts the
test at the walk that found it. Walk numbers are seeds from 0. "Step" is the input of that walk where the driver
call aborted (run [49769671805][dump]).

| Target | Generated walks (clean vendor) | Aimed schedule + Ready monitor | Verdict |
|---|---|---|---|
| R-01 | missed: no walk flags a read, the model has no read-commit oracle (as scoped before issue 59; `wide_read` adds one, see Gap closures) | detected: monitor invariant `read_commit` at line 6 (the fifth event) of a schedule that `raftrs.spock` replays as a pass ([49761483244][aimed]) | detected only with the new effect-handler invariant |
| R-02 | reached by unaimed `wide_persist` walks on the effect-syntax model: restarts with applied above the stored commit, then the abort (`durable-cut` job of `findings.yml`, which fails below one such walk). The unaimed hits are the commit 0 / applied 1 shape (a crash keeping only the durable cut), not the aimed stored commit 2 / applied 3 | detected as the documented contract hazard (`lib.rs:304-309`): the model matches the campaign after the crash and raft-rs aborts with `applied(3) is out of range [prev_applied(3), committed(2)]`; keeping every write conforms | detected on the effect-syntax model (issue 56); the legacy-pinned jobs run the pre-56 driver |
| R-03 | aimed: see the row above; generated walks of `wide_local`: a walk never takes a step that leaves the state as it was, and the model drops an entry-less read, so unprobed walks cannot step one. Probed walks (every input tried in every state a walk reaches) abort on the vendored build, at the read or the empty proposal | aimed: detected | detected by probed walks and the aimed schedule |
| R-04 | missed on the fixed vendor (nothing to find). With #511 put back behind `test-issue-511`: detected in 11 of 12 models, first at walk 0 to 8 (walk 0 in `wide_group`, `wide_config` and `wide_persist`; `wide_group` aborts at step 4, `wide_config` at step 15) as the panic `term should be set when sending MsgRequestPreVoteResponse` ([49767087157][seed]); `wide_no_pre_vote` correctly never | detected on the seed (`send_defined` at line 2 and the panic), clean on the fixed code ([49761483244][aimed]) | detected with the seed |
| R-05 | detected: the `raft.rs:966` unwrap, first at walk 60 (`wide_lease`, step 59), 508 (`wide_restart`, `wide_skip_bcast`, step 56), 1155 (`wide_group`, step 57), 1228 (`wide_conf`, step 44); six of the other seven ran clean for 1500 walks; `wide_snap` aborted at walk 88 with `Driver(Broken("snapshot out of date"))`, so its R-05 status is unknown ([49767054732][clean]) | detected at step 19, after a strict pass of the first 18 ([49761483244][aimed]) | detected |
| R-07 | missed: the model and driver refuse `campaign` for a non-member, so no walk takes it | detected: `campaign_guard` at line 2, then the abort at `raft.rs:1345` (step 25 of the schedule) with the driver guard lifted by the test-only feature | detected only with the guard challenged |
| R-08 | reached: about 9% of unprobed walks of `wide_snap_async` (53 of 600) get a node to the persisted, unapplied snapshot; those that campaign there abort at the scan (known-bug aborts, counted as such). See the PR for run ids. | aimed: abort at `raft.rs:1706` where the model enables the campaign | detected, known-bug abort |
| F10 | out of scope, not run (no durable-cut restart) | not applicable | out of scope |

Incidental, not analysed: the clean walks also gave three strict divergences, `wide_conf` walk 213 (line 61),
`wide_snap` walks 32 and 38 (lines 57 and 54), and `wide_snap` aborts the driver at walk 88 with
`Driver(Broken("snapshot out of date"))`. None touches an R-id; they are model or driver gaps for another thread.

### Shared model edits of the snapshot-with-delayed-apply widening (issue 58)

Three actions of `raftrs.spock` that every instance shares changed, because `wide_snap_async` could not stay correct without them. They change what the older instances that reach them do, so base and head of those are not claimed to agree:

- `handle_heartbeat_response` resends on `matched < last_index || pending_request_snapshot != 0` (raft-rs, `raft.rs:1989`). The second term is reachable only after `request_snapshot`, so only `wide_snap`, `wide_snap_async` and `wide_all` (which `ng_spock_ref`'s types are generated from) behave differently. The `wide_snap` and `wide_all` walks and probes gain a resend they did not have, a correction toward raft-rs, with no change to the instances without `request_snapshot`.
- `compact` requires `applied > first_index` and compacts to `applied` (it compacted to `commit`). An application does not compact past what it applied. Sync instances apply what they commit, so for them this is the old behavior; it differs in `wide_snap_async`, `wide_async` and `wide_all`.
- `restart` starts the applied index at `first_index - 1` (`RaftLog::new`), a floor the instances that never held a snapshot above `applied` never reach.

The parity job (`snapshot_apply=parity`) therefore compares eleven instances (a search prefix of 200000 states and walks of seeds 0 to 19) and leaves `wide_snap` and `wide_all` out of its claim, since the heartbeat resend changes them. `wide_async` stays in: its `compact` change could differ from the base where applied lags commit, and the compared prefix and walks showed no difference, which a prefix does not rule out. Evidence on those two is the aimed tests and walks of `wide_snap_async`, which shares the actions.

### Gap closures

Each is an effect handler on a second projection of the Ready stream (`ready.spock`, the `Application` and
`Transport` effects, checked with the Vrai effect-trait spock and the Discipline checker), because
`raftrs.spock` is written in the older `interface` dialect that checker cannot read. The projection is fed
only observations of real walks (`tests/known_bugs/monitor.rs`), so a violation is a fact about raft-rs, not
about the projection.

- R-01: `Application::request` records the highest commit of any node when a read is made (the ghost floor, by
  FIFO position, since the context is reused); `answer` returns it; `read_commit` says every ReadState
  index is at or above it. Red: `r01_delayed_echo`. Green: `r01_reuse_after_completion` and the first answer
  of the same schedule. Not shown: a raft-rs with the #600 fix, which the vendor does not have.
  Classification (a judgment call, not a fact of the code): R-01 is best read as a caller-contract hazard.
  `read_only.rs` makes it the caller's duty to tell a ReadState's request apart through `request_ctx`, and offers a
  unique id as the example (`ReadState`, lines 40-45); it does not forbid reuse. A heartbeat echo carries only that
  context, so with a reused one the stale echo of an old request satisfies a later request, whether the earlier one
  was still pending (the schedule above) or had completed (the echo outlives it). A caller that retries under a fresh
  context stays pending (the findings test with `Z`). Upstream tracks this as #600; a fix there may change the
  protocol, and the vendor does not have one, so "no fix possible" is not claimed. The oracle is `wide_read`
  (`raftrs.spock`: the `asks` ghost record, `read_commit`, `read_commit_unique`; driver `Instance::Read`;
  `tests/read_fresh.rs`). `read_commit` holds every ReadState to the floor of its request. `read_commit_unique`
  counts only a stale ReadState whose own context was requested once, at any node: a caller that follows the unique
  id rule cannot have mistaken it for another's answer. It is not a clean defect detector: raft-rs releases every
  request queued before the one an echo names, so Y (requested once) goes stale as collateral of X's reuse, and the
  R-01 schedule itself fires it. The sound defect check is the ledger's: a stale ReadState in a walk where no context
  was reused anywhere (`defects` in `READ-LEDGER`, and `reused` in `READ-WALK`), which raft-rs has not produced.
  `wide_read`'s `next_read` keeps `drop` for echoes, so it has the behaviors of `wide_restart`, with the echo
  delivered under its own name (`deliver_echo`) so that walks can weigh it. R-01 hits in hosted walks are
  informational: the gate fails on a defect or an unexplained failure, not on a hazard hit.
- R-04: `Transport::pre_vote_response` is the Raft::send term rule; `Fixed` keeps the term-0 exception for a
  rejected pre-vote, `Seed` drops it (the same change as the `test-issue-511` feature in `vendor/raft-rs`).
  Red: the seeded build, in the aimed test and in the walks. Green: the default build, same test and walks.
- R-07: the guard that hides it is the member check in `campaign` (`raftrs.spock:2144`, `lib.rs`
  `Driver::campaign`). It stays in the walks, because lifting it in the model needs etcd's promotable
  semantics there and changes every walk. The aimed test lifts it in the driver only (`test-removed-campaign`),
  and `Application::campaign` states the contract: a non-promotable node never starts an election.
  Red: `r07_removed_campaign`. Green: a fresh member's campaign passes both oracles. Not shown: a raft-rs
  with a `promotable` check in `hup`.

[dump]: https://github.com/joshvera/conformance-testbed/actions/runs/49769671805
[aimed]: https://github.com/joshvera/conformance-testbed/actions/runs/49761483244
[seed]: https://github.com/joshvera/conformance-testbed/actions/runs/49767087157
[clean]: https://github.com/joshvera/conformance-testbed/actions/runs/49767054732

[reflex]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md
[f1]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-1-first-advance-aborts-when-the-applied-index-is-ahead-of-the-stored-commit-index
[f2]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-2-a-msgreadindex-without-entries-aborts-the-leader
[f3]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-3-a-term-0-node-that-refuses-a-pre-vote-sends-a-message-with-term-0-and-aborts
[f5]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-5-a-leader-that-applies-its-own-removal-aborts-on-the-next-persisted-entry
[f6]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-6-a-leader-that-applies-its-own-removal-aborts-on-the-next-commit
[f7]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-7-a-removed-node-asked-to-campaign-aborts-on-winning
[f8]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-8-a-campaign-after-a-persisted-unapplied-snapshot-aborts
[f9]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-9-a-reused-read-context-lets-a-stale-echo-answer-a-read-at-a-deposed-leader
[f10]: https://github.com/reflex-prover/reflex/blob/c7f6215aba402981b3d754dd486fe4e33db06de3/docs/ghost-log/raftrs/findings.md#finding-10-a-single-voter-leaders-early-send-outlives-a-crash-that-loses-its-new-term

## How this was checked
## How this was checked

Scope verdicts (the table above) come from reading, with greps: I read `specs/raftrs/raftrs.spock` (inputs, `step`, read index, conf changes, persist, restart, invariants), `crates/drivers/raftrs/src/lib.rs` (`Instance` configs, the Ready loop, `restart`, `campaign`, `read`, `deliver`, `apply_entries`), the probe filters in `tests/common/mod.rs`, the weights and instance list in `eval/raftrs/dispatch.json`, and the verdict path in `crates/harness/src/eval.rs`. Scope is against `vendor/raft-rs`, the build the driver links, not the unmodified git rev the findings crate tests. They differ in #511 (and #597), which matters only for R-04. I grepped the vendor for each abort site: those of R-02, R-03, R-05, R-07 and R-08 are present (`raft.rs:398`, `963`, `1164`, `1343`, `1632-1700`, `2266`; `raft_log.rs:322`); R-04's is patched; R-01 and F10 have no abort. The default matrix (`RAFTRS_MODELS`) runs eleven instances and leaves out `wide_persist`, `wide_defer`, `wide_multi`, `wide_batch` and `wide_fetch`; of these only F10 depends on one (`wide_persist`). This checkout has no aimed configs. They exist on the unmerged branch `origin/claude/project-thread-9uy6sh` (dbf897c: `eval/raftrs/aimed/`, `eval/raftrs/aimed.py`, `crates/drivers/raftrs/tests/aimed.rs`), hand-written input sequences replayed strictly against one model. I read its README, the headers of the two scripts and all five cases in `cases.py` (364, 378, 384, 257, 442); each targets a mutant, none a ReFlex schedule. Line numbers are for this commit.

Detection cells and the Results section come from four hosted runs, all `findings.yml` workflow_dispatch runs on `codex/raftrs-detect`:

- [49769671805][dump]: the walk dump behind the step numbers in Results.
- [49761483244][aimed]: aimed schedules replayed with the Ready monitor (R-01, R-04, R-05).
- [49767087157][seed]: R-04 walks on the `test-issue-511` seeded build.
- [49767054732][clean]: 1500 walks per model on the clean vendor over twelve instances (R-05 and the incidental divergences).

The verdicts are judgments from the code, and a detection run can overturn any of them.

### Local messages with no entry or several (issue 57)

`read_entries(n, k, c)` and `propose_entries(n, k)` are in `wide_local` (`wide_conf` plus restarts) and `wide_all`
only, so every other instance has the state space it had. Outcomes and where each comes from:

| Input | Model | Source |
|---|---|---|
| read, k = 0, leader not yet committed in its term | dropped | `raft.rs` step_leader drops a local request there, before it looks at entries |
| read, k = 0, leader committed in its term | dropped | the same function drops a remote request without an entry as "invalid format"; the committed arm and `handle_read_index` index `entries[0]` instead (R-03), which the vendored build aborts on |
| read, k = 2 | served as `read` with the first entry's context | model choice: the contract is silent on a second entry, and raft-rs reads only the first (`ReadOnly::add_request`, `handle_ready_read_index`) |
| propose, k = 0 | rejected with no effect, at any leader | what a correct node does is the model's call; the vendored build reaches `fatal!("stepped empty MsgProp")`, a second known-bug abort (`test-drop-empty-propose` drops it) |
| propose, k = 2 | both appended in the leader's term, one append broadcast | only without a size limit, as `propose_pair` |
| any input at a node that is not a leader | not enabled | model choice: a follower forwards the message, and `Msg` has no entry count to tell a bare read from one with the empty context |

Controls: `just widen-local-msg-controls` (aimed, red and green), `just widen-local-msg-walks` (generated walks with probes),
`just widen-local-msg-parity` (base against head on one Spock). Hosted: `just widen-local-msg-dispatch`.
