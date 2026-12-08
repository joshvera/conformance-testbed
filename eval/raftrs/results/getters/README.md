# Getters view and restore mutants (infection audit)

`audit.py` on the branch's driver, `RAFTRS_VIEWS=1`, spock test-generation 5cefa1b
(`SPOCK_VM=1`), the audit-dispatch walk weights, 3 seeds x 10 walks on `wide_snap`,
`wide_forward` and `wide_async` (261,156 clean events, 0 view disagreements).

| Mutant | Change | Result |
|---|---|---|
| raftrs-040 | `snap` -> None | caught by `getters` on wide_snap (commit after restore vs snap's index), 2,270 events |
| raftrs-046 | `ready_read_count` -> 0 | not infected: equivalent under a synchronous pump (no read state is left between inputs) |
| raftrs-047 | `ready_read_count` -> 1 | caught by `getters` (reads) at step 0, every instance |
| raftrs-048 | `soft_state` -> default | caught by `getters` (role, leader) at walk 0 step 0, every instance |
| raftrs-446, 447 | `restore`: own progress `maybe_update(next_idx + 1)`, `(next_idx / 1)` | hidden (`raft/prs` only), as in the matrix audit; equivalent, no view |

Why 446 and 447 are equivalent: `restore` passes `last_index` as `next_idx`, so the clean
value of the node's own `matched` is the log length - 1, and the mutants make it the
length + 1 or the length. A node's own progress is read only on leader paths
(`maybe_commit`, `on_persist_entries`, `quorum_recently_active`,
`check_group_commit_consistent`), and `become_leader` calls `reset`, which rewrites it
from the persisted index first. Restore runs only on a follower. Only an application
that reads `Raft::prs()` on a non-leader could tell.
