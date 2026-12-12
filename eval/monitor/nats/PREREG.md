# NATS JetStream: does a state monitor see replica loss that NATS does not report?

Written before any harness code. Follows the etcd case ([../etcd/RESULTS.md](../etcd/RESULTS.md)),
where etcd's own corruption check caught every run and the monitor only won on latency. NATS
JetStream has no cross-replica consistency check, so this asks whether the monitor catches
something nothing else reports.

## Target

nats-server v2.12.1 (fab5f999a25dfcdbd4c80d6f7c43cf87f571968f), the version of Jepsen's
analysis, and v2.12.9 (5919e2bb31ba21cd3f3da4f148f5f5cd44e1faf7), the newest 2.12 release,
official linux-amd64 binaries. The fault is that of nats-io/nats-server#7549: single-bit
flips in a stream's `.blk` files on a minority of nodes. A maintainer's comment on that issue
says a failed per-message checksum truncates the rest of the block, which can leave a
mid-stream gap, and that there is no mid-stream detection or reconciliation between peers.
Jepsen reports lost acknowledged writes and replicas that disagree. No release names a fix,
so v2.12.9 is an exploratory arm, not a fixed control.

## Setup

5 servers on one machine, JetStream file storage, `sync_interval: always` (as in #7549). One
stream, replicas 5, subjects `t.>`, no limits, no deletes. A publisher sends unique payloads
and records every acknowledged (payload, seq). 120 s per run, then faults stop, all servers
run, and the cluster gets 20 s to settle.

Faults, every 4-8 s: pick 1 or 2 servers (a minority), `kill -9`, and in the corruption arms
flip one random bit in one random `.blk` file of the stream on each, then restart after 1 s.
Seeded.

| arm | version | faults | runs |
|---|---|---|---|
| A | 2.12.1 | kill + bit flip | 10 |
| B | 2.12.1 | kill only (control) | 5 |
| C | 2.12.9 | kill + bit flip | 10 |

## What each check sees

- **Monitor** (the subject): a scraper reads every server's `/jsz?streams=true` every 200 ms.
  Each sample is that server's local replica state: messages, first_seq, last_seq,
  num_deleted. The workload never deletes, so every replica sample must have
  `num_deleted = 0` and `messages = last_seq - first_seq + 1` (P1, no hole). Per server, in
  sample order, `messages` must not decrease (P2). Both are facts of the workload, not of
  NATS internals. The monitor reports the first violation.
- **NATS's own signals** (the baseline): any `/healthz` poll (1 s) that is not ok more than
  30 s after the last restart, and any server log line at `[ERR]` or whose text matches
  `corrupt|checksum|lost|truncat|mismatch|rebuild|inconsisten`.
- **Gold** (not a monitor; needs the whole history): after settling, a consumer reads the
  whole stream; an acknowledged payload that is missing is a lost write. Also the final
  replica states: replicas that disagree on messages or last_seq after settling diverged.

## Bars

- **False alarms:** any monitor violation in arm B. One unexplained false alarm sinks the result.
- **Sensitivity:** in arms A and C, the monitor fires in every run where gold finds lost
  acknowledged writes or final divergence. Fewer than 3 such runs in A + C: inconclusive.
- **Evidence for a new catch:** at least one run with gold loss or divergence in which the
  monitor fires and NATS's own signals stay silent.
- **Against:** a false alarm, a missed gold run, or NATS's signals firing in every run the
  monitor fires in, no sooner than the monitor.

Monitor violations in corruption runs where gold finds nothing (a replica lost data and
recovered it from peers) are reported separately: they are true replica faults, not false
alarms, and not evidence of a stream-level loss.

## Amendment 1 (after 3 smoke runs, before the campaign)

Smoke runs (2 with flips, 1 kill-only, 40-60 s) showed every restart logs route dial errors at
`[ERR]` ("Error trying to connect to route") and "Stream state outdated, last block has
additional entries, will rebuild", flips or not. As written, the baseline would fire in every
run, the control included, which says nothing. So the log baseline excludes those two
messages, and a baseline signal in arm B counts as a baseline false alarm. In the smoke runs
the flips truncated replicas by thousands of messages, peers caught them up, no acknowledged
write was lost, and no log line mentioned a checksum or truncation. The monitor and the bars
are unchanged.
