# NATS JetStream bit flips: results

Pre-registration: [PREREG.md](PREREG.md) (f3de02e before code; amendment 1 in f330f0a after
3 smoke runs, before the campaign). nats-server v2.12.1 (fab5f999a25d) and v2.12.9
(5919e2bb31ba), official linux-amd64 binaries; 5 servers on one machine, one R5 file stream,
`sync_interval: always`, 120 s of faults + 25 s to settle per run, 3 runs in parallel.
Per-run table: [results/table.md](results/table.md).

## Summary

- **The monitor fired in 20 of 20 bit-flip runs and 0 of 5 kill-only controls.** Every flip
  silently truncated that replica's copy, often by tens of thousands of messages. NATS logged
  nothing about it: no line mentioned a checksum, a truncation or lost data in any run.
- **Seed 8 lost acknowledged writes on both versions**: 99,177 of 135,842 (v2.12.1) and
  113,195 of 149,881 (v2.12.9). Four of five replicas ended stuck at different lengths. NATS's
  pre-registered signals stayed silent in both runs: no late healthz failure, no log signal.
  The monitor fired at 9.5 s, long before the loss (which happened around 80-100 s).
- **v2.12.9 still leaves a mid-stream gap** (#7549's mechanism): in C-v2.12.9-1, n1 ended with
  `num_deleted = 110,902` and did not change in its last 40 s. Only the monitor's hole check
  (P1) fired on it; NATS logged only connection noise.
- **One acknowledged message came back corrupted** (A-v2.12.1-0): seq 27,938 was acknowledged
  for payload `p-27937` and read back as `937`. The monitor cannot see this: it watches
  counts, not contents. Gold caught it.
- By the pre-registered bars: no false alarm; the monitor fired in every run with gold loss or
  final divergence; and at least one run (both seed-8 runs) had gold loss with the monitor
  firing and NATS silent. **This meets "evidence for a new catch."**

## The catch, honestly sized

The monitor fires on every replica truncation, and most are repaired from peers within
seconds. So in this campaign it says "a replica silently lost data" (true in every flip run)
and cannot say "the stream lost acknowledged writes" (true in 3 of 20). It is a
degraded-redundancy alarm, like a RAID controller's, for a system that has none. A post-hoc
stream-level variant (the highest count across replicas falls) fired in 17 of 20 flip runs,
so it did not separate the loss runs either; it is not part of the result.

## Table by arm

| arm | runs | monitor fired | gold: lost acked writes | stuck or holed replica at end | healthz not ok >30 s after a restart | log signal |
|---|---|---|---|---|---|---|
| A, 2.12.1, kill + flip | 10 | 10 | 2 (99,177; 1 corrupted) | 1 (seed 8) | 5 | 3 |
| B, 2.12.1, kill only | 5 | **0** | 0 | 0 | 0 | 2 |
| C, 2.12.9, kill + flip | 10 | 10 | 1 (113,195) | 2 (seed 8; seed 1 hole) | 4 | 6 |

"Diverged at end" in results/table.md also counts replicas that were still catching up when
the run ended (catch-up runs at ~4k msg/s with fsync on every write); only stuck or holed
replicas are counted above. Log signals are pre-registered matches after amendment 1; all
of them, in every arm, are "Error flushing: writev ... connection reset" on killed
connections, so the log baseline fired in 2 of 5 controls and carries no information.
healthz late failures were "stream not current" during catch-up; none occurred in either
seed-8 run.

## Notes

- Seed 8 ended with identical replica states on both versions. The seeded flips hit the same
  offsets of the same files, and the payloads (`p-<n>`) give both runs the same byte layout,
  so the truncation points match. This is an inference from the flip log, not checked further.
- No NATS release names a fix for #7549, and v2.12.9 behaved like v2.12.1 here.

## Limits

- Bit flips are injected while a server is down, one random bit per victim per fault, at a
  much higher rate than real disks. The control isolates the flips; it does not make the rate
  realistic.
- One machine, no partitions or pauses; 120 s runs; 10 runs per arm.
- The monitor reads `/jsz` every 200 ms, not logs. The properties hold only for a stream that
  never deletes or expires messages; a stream with limits needs first_seq-aware bounds.
- Its first violation is the first truncation, not the loss, so a "detection delay" for the
  seed-8 loss is not meaningful here.

## Reproduce

    eval/monitor/nats/campaign.sh BIN_DIR OUT   # BIN_DIR/v2.12.1/nats-server, BIN_DIR/v2.12.9/nats-server
    python3 eval/monitor/nats/report.py OUT

Needs `pip install nats-py`.
