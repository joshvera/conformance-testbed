# Production monitor experiment (F0021): pre-registration

Written Dec 11, 2026, before any code for this experiment. Branch `claude/project-thread-8a7hn4`
of conformance-testbed (off `claude/project-thread-b12j1d` f228d86); vrai F0021 rev 3 (2eec665).

## Question

Do properties-only monitors over per-node logs of a real raft-rs cluster catch faults that
(a) raft-rs's own assertions and panics and (b) the driven-walk conformance results of the
F0014 case study do not? And can most monitored keys be judged on such logs?

## Setup

- `rnode`: one OS process per node, tikv/raft-rs 0.7 (vendored) `RawNode`, UDP on localhost,
  `MemStorage` rebuilt at start from a write-ahead file on disk (written and `fsync`ed per
  Ready). No snapshots, compaction or conf changes.
- `cluster.py`: 3 nodes, 40 s per run. Every 2-4 s it `kill -9`s a random node and restarts it
  0.3-1 s later; every 3-6 s it partitions one random node for 1-2 s. Leaders propose a value
  every 30 ms. Seeds fixed per run.
- Each node writes JSONL in the RFD0014 envelope, `seq` per process run, with F0021 rev 3's
  `begin` fields (`producer`, `scope`, `incarnation`, `prev_last`). Lines: `load` (after
  replay), `save(term, vote, commit, last_index)` and `append(entries)` logged after the fsync
  returns, `became_leader(term, node)`, `vote(term, voter, candidate)`, `apply(index, term,
  hash)`.
- `monitors.py` (no Spock engine), F0021 rev 3 semantics:
  - lattice: one leader per term; one vote per (term, voter); applied entries agree per index;
    appended entries agree per (index, term) (first half of log matching).
  - ordered, per node: saved term never decreases within an incarnation; a `load` is not older
    than the last logged save of the previous incarnation (term, vote at that term, last
    index), judged only across continuous restarts (`prev_last`).
- Faults (`RNODE_FAULT`), in the storage layer below the logged interface, so the log records
  what raft asked to save: the 22 F0014 names where they apply to this persistence path
  (snapshot, compaction and conf-change faults do not apply and are reported as not
  reachable), plus `nosync` (writes buffered in the process and flushed lazily, so `kill -9`
  loses them: a disk that drops unsynced writes) and `apply_uncommitted` (the application
  applies entries before they commit: commit without a quorum).

## Measures

Per fault, 5 runs; clean, 20 runs. For each run: monitor verdicts (which property, first
violation), raft-rs panics or errors in node stderr, and for ordered keys the share judged
vs `undetermined`. Baseline (b) is the F0014 §4 per-fault result for the same name
(`eval/raftrs/effects/faults*.json`). A per-node `spock trace` is not run: `raftrs.spock`
models the whole cluster with driver-delivered messages, and no per-node model exists.

## Decision rule (fixed now)

- **False alarms**: any monitor violation in the 20 clean runs fails the experiment until
  explained; an unexplained one kills the design as specified.
- **Kill** if the monitors catch no fault that both (a) and (b) miss, or if more than half of
  ordered keys end `undetermined` across clean runs.
- **Build** (proceed with F0021 step 1) if the monitors catch at least one fault that both
  (a) and (b) miss, in at least 3 of its 5 runs, with 0 false alarms.
- Anything between is reported as such; no new bars after the data.
