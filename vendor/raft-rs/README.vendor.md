# Vendored tikv/raft-rs

tikv/raft-rs at 975ce71 (master, Dec 2026), Apache-2.0 (LICENSE), vendored for the raft-rs
conformance experiment (`specs/raftrs`, `crates/drivers/raftrs`). Changes from upstream:

- removed `.github`, `media`, `bors.toml`, and the `[workspace]` table (the testbed's workspace
  holds these crates); the test harness package is renamed `raft-harness` (its library is still
  `harness`), since the testbed has its own `harness` crate;
- the two fixes the experiment treats as the correct implementation, in their own commit:
  #597 (a transfer vote skips the priority check, tikv/raft-rs PR 597) and #511 (a pre-vote
  rejection from a node at term 0 is sent instead of tripping the term assertion);
- `test-tolerate-compacted-scan` (testbed only): the `Raft::hup` scan starts at the log's first index, the
  green control of R-08;
- the `spock-trace` feature (Arm A instrumentation), in its own commit.
