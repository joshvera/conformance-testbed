# raft-rs findings: standalone reproductions

Tests for the four raft-rs bug candidates that Spock walks of the widened raft-rs model
turned up (research report "raft-rs full widening", Dec 7 2026). They use only the public
`RawNode` API and `MemStorage`, against unmodified upstream `tikv/raft-rs` master
`975ce718a4116b43a9491d90292bb4183f1c65d4` (Dec 1 2026), with default `Config` except
where a test says otherwise.

Each test asserts the faulty behavior, so `cargo test` passes while a bug is present. A
test failing with `BUG NOT REPRODUCED` means upstream changed: bump `rev` in `Cargo.toml`
to check a fix.

```
cd findings/raftrs && cargo test
```

| # | Candidate | Verdict | Test |
|---|---|---|---|
| 1 | A conf change dropped for its size still sets `pending_conf_index` | Bug (liveness). The retry returns `Ok` but is replaced by an empty entry; only a third attempt works. Same code in etcd-io/raft | `c1_dropped_conf_change.rs` |
| 2 | `hup` has no promotable check | Bug. A node that applied its own removal campaigns, wins, and panics in `become_leader` (`raft.rs:1339`). A learner that campaigns becomes leader. etcd's `hup` checks `promotable()` | `c2_unpromotable_campaign.rs` |
| 3 | A leader that removed itself stays leader | Bug. Known in part: open PR tikv/raft-rs#584 fixes the wedge (heartbeats suppress elections, proposals dropped). Not in #584's description: if the Ready that applies the removal also carries new entries, `advance` panics in `on_persist_entries` (`raft.rs:1160`) | `c3_leader_removes_itself.rs` |
| 4 | `MemStorage::snapshot(request_index)` above the commit keeps the commit's term | Bug in the test storage. A follower's `request_snapshot` installs `(n, term of commit)` for an uncommitted `n`, and sets its commit to `n` | `c4_memstorage_snapshot_term.rs` |

`src/lib.rs` is a synchronous cluster driver: one FIFO message queue, `handle_ready` per
node (persist, apply conf changes, `advance`), `deliver` and `stabilize`.

## ReFlex known answers

These tests adapt the schedules documented by [ReFlex][reflex] ([MIT license](REFLEX-LICENSE))
to this crate's cluster and upstream pin. They use no ReFlex runtime or port code.
The original report tested `ad13f3d9`. This crate uses the unmodified git revision above,
including the term-zero assertion that the testbed's default vendor patch changes.
A passing reproduction establishes a result for that schedule only. It does not
count as detection by a generated walk.

| Target | ReFlex finding | Observation on the upstream pin | Test |
|---|---|---|---|
| R-01 | [9][f9] | After quorum commit 3, an old echo releases a fresh read at 1 when the caller reuses X. A fresh retry stays pending. This violates the unique-context caller requirement. | [r01][safety] |
| R-02 | [1][f1] | A restart with applied 3 and stored commit 2 fails on the first advance. | [r02][panics] |
| R-03 | [2][f2] | A local empty-entry read message after the term commit panics. Normal `read_index` supplies an entry. | [r03][panics] |
| R-04 | [3][f3] | Unequal priorities cause a pre-vote rejection before the receiver has a term. | [r04][panics] |
| R-05 | [5][f5], [6][f6] | Removing a leader leaves no self progress. Persisting the suffix can panic, as can committing an already persisted suffix. | [c3](tests/c3_leader_removes_itself.rs), [r05][panics] |
| R-07 | [7][f7] | A former leader steps down before applying its removal, then campaigns and panics on winning. | [r07][panics], [c2](tests/c2_unpromotable_campaign.rs) |
| R-08 | [8][f8] | Campaigning between snapshot persistence and application scans compacted entries. | [r08][panics] |
| F10 | [10][f10] | A single voter sends before fsync and loses its term on restart. The voter applies Y and its learner applies X at index 2, term 1. | [f10][safety] |

Finding 4 was withdrawn. F10 is a design-time finding with no R-id.

[safety]: tests/reflex_safety.rs
[panics]: tests/reflex_panics.rs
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
