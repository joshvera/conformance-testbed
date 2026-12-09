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
