# etcd defrag-crash test (F0021 production monitor): pre-registration

Written Dec 11, 2026, before the harness. Branch `claude/project-thread-8a7hn4` of
conformance-testbed. Binaries: official etcd v3.5.5 (Git SHA 19002cfc6) and v3.5.6 from
storage.googleapis.com/etcd. vrai F0021 rev 3 (2eec665).

## Question

Can a properties-only monitor that sees only what production can see catch the real etcd 3.5.x
bug "inconsistent revision caused by crash during defrag" (fixed in 3.5.6 by PR 14730), and how
fast, compared with etcd's own corruption check? The monitor sees each member's `(raft applied
index, revision)`, polled from the status API. The baseline check is
`--experimental-corrupt-check-time` plus `--experimental-initial-corrupt-check`.

## Setup

- 3 members on localhost, all started with `--experimental-initial-corrupt-check=true
  --experimental-corrupt-check-time=60s`. The baseline's detection time is when a
  member's log or `alarm list` first shows a CORRUPT alarm or a corruption exit.
- Load: puts of 1 KiB values over the HTTP gateway, about 60 MB of data before faults, with
  deletes and compaction so that defrag takes measurable time.
- Faults, every 4-8 s: `defrag` on a random follower, then `kill -9` of that member after a
  random 0-1.5 s, then a restart 1 s later. A run lasts 180 s. Seeds are fixed.
- Monitor (`monitor.py`): polls `/v3/maintenance/status` on every member every 200 ms, as a
  production scraper would; failed polls are just missing samples. Each sample is
  `(member, applied index i, revision r)`. The lattice property: for any two samples from any
  members with `i <= j`, `0 <= s - r <= j - i`. Each raft entry raises the revision by at most
  one, so a correct cluster can never violate this. It is a pairwise check over a growing set,
  so order and duplicates don't matter, and a lost sample only hides evidence.

## Runs

- v3.5.5 with faults: 10 runs.
- v3.5.6 with faults: 10 runs (fixed control).
- v3.5.5 without defrag (kill -9 only): 5 runs (clean control).

## Decision rule (fixed now)

- **False alarms:** any monitor violation on v3.5.6 or on the clean control is a false alarm.
  One unexplained false alarm sinks the result.
- **Evidence for the monitor:** it fires in at least 5 of 10 v3.5.5 runs with 0 false alarms.
  Then report its detection delay (from the first faulty restart to the first violation)
  against the baseline's.
- **Stronger evidence:** in those runs, the baseline misses or is at least 10x slower.
- **Against:** the monitor fires in fewer than 5 of 10 v3.5.5 runs, the bug can't be
  reproduced, or the baseline catches every run within the monitor's delay.

## Amendment 1 (before any run)

etcd's status call reads the applied index and the revision at different moments, so under
load one sample can pair an index with a later revision. That would be a scraper artifact,
not a member fault. So:
- A sample counts only when two back-to-back status reads of a member agree on both values.
- The load runs in bursts with 0.4 s quiet gaps, which is where such samples come from.

The property and the bars are unchanged.
