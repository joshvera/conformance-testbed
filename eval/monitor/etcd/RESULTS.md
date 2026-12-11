# etcd 3.5.5 vs 3.5.6: results

Pre-registration: [PREREG.md](PREREG.md) (56d6027, amendment 1 in 52080bd before any run,
amendment 2 in e5f25f9 after campaign 1 and before campaign 2). Binaries: etcd v3.5.5
(Git SHA 19002cfc6) and v3.5.6 (cecbe35ce), official release tarballs. Harness at e5f25f9.
Cloud container, 3 members per run on local disk, 3 runs in parallel, 180 s per run.

## Summary

- The lattice monitor caught the defrag-crash bug in **20 of 20** v3.5.5 runs, a median
  **1.1-1.2 s** after the faulty restart (range 0.5-1.7 s).
- etcd's own corruption check (`--experimental-initial-corrupt-check`,
  `--experimental-corrupt-check-time=60s`) also caught **20 of 20**, a median **31-37 s** after
  the same restart (range 9-98 s). It was at least 10x slower in 18 of 20 runs.
- **As pre-registered, campaign 1 failed the false-alarm bar**: 3 false alarms in 15 runs, all
  from a one-revision torn status read. With amendment 2 (allow that tear), the confirmation
  campaign on new seeds had **0 false alarms in 15 runs** and the same 10 of 10 detections.
- The monitor found no bug that etcd's check missed. What it adds here is latency: about
  30x sooner, from two status reads per member per 200 ms, against a 60 s full-keyspace hash.

## Property

For status samples (applied index i, revision r) and (j, s) from any members, with i <= j:
`0 <= s - r <= j - i`, since each raft entry raises the revision by at most one. The monitor
keeps the lowest and highest revision seen per index (a lattice: min/max) and checks each new
sample against its three nearest indexes on each side. Order, duplicates and lost samples do
not change a verdict. The property is hand-written for etcd; it is not derived from a model.

## Campaign 1 (seeds 0-9, pre-registered monitor)

| group | runs | monitor fired | etcd's check fired |
|---|---|---|---|
| v3.5.5, defrag faults | 10 | 10 | 10 |
| v3.5.6, defrag faults | 10 | **2** (false) | 0 |
| v3.5.5, no defrag | 5 | **1** (false) | 0 |

Each false alarm (3.5.6-5 at 58.7 s, 3.5.6-9 at 101.6 s, 3.5.5-clean-3 at 175.0 s) is outside
the bound by exactly one revision, and the same index was seen with two revisions one apart.
etcd raises the revision before it sets the applied index, and amendment 1's double read can
land twice in that window. The true catches are 2 to 100 revisions out (median 52). Per-run
table: [results/campaign1/table.md](results/campaign1/table.md).

## Campaign 2 (seeds 10-19, monitor `--slack 1`, chosen before this campaign)

| group | runs | monitor fired | etcd's check fired |
|---|---|---|---|
| v3.5.5, defrag faults | 10 | 10 | 10 |
| v3.5.6, defrag faults | 10 | 0 | 0 |
| v3.5.5, no defrag | 5 | 0 | 0 |

In campaign 2, both monitor columns of the table are the slack-1 monitor. Per-run table:
[results/campaign2/table.md](results/campaign2/table.md).

## Detection delay

Measured from the last member restart before the first detection by either check (amendment 2:
kills shortly after a defrag returns also trigger the bug, so the "mid-defrag" flag undercounts).

| | monitor min / median / max (s) | etcd's check min / median / max (s) | etcd / monitor, median | runs >= 10x |
|---|---|---|---|---|
| campaign 1 | 0.68 / 1.10 / 1.65 | 9.3 / 31.5 / 98.2 | 30x | 9 of 10 |
| campaign 2 | 0.54 / 1.19 / 1.34 | 10.0 / 37.4 / 55.0 | 30x | 9 of 10 |

etcd's check fired by alarm in 17 runs and by the initial hash check at a later restart in 3.

## Against the bars

- False alarms: failed as written in campaign 1 (explained, a scraper artifact); passed in the
  confirmation campaign with the amended monitor.
- Evidence for the monitor (fires in at least 5 of 10 with 0 false alarms): met in campaign 2.
- Stronger evidence (baseline misses or is at least 10x slower): 9 of 10 runs, not all; the
  baseline never missed.

## Limits

- etcd's check period is configuration. A shorter `corrupt-check-time` would narrow the gap,
  at the cost of hashing the whole keyspace on every member each period.
- One machine, local disks, no network faults or partitions; the fault schedule is the
  harness's (defrag a follower, kill -9 within 1.5 s, restart after 1 s, every 4-8 s).
- Delay anchor and slack are post hoc choices; slack is confirmed on new seeds, the anchor is not.
- The samples come from a scraper, not from logs. A log pipeline with the same two fields
  would feed the same monitor; that pipeline was not tested.

## Reproduce

    eval/monitor/etcd/campaign.sh BIN_DIR OUT                                  # campaign 1
    SEED_BASE=10 MONITOR_ARGS="--slack 1" eval/monitor/etcd/campaign.sh BIN_DIR OUT  # campaign 2
    python3 eval/monitor/etcd/report.py OUT

`BIN_DIR` holds `3.5.5/etcd`, `3.5.5/etcdctl`, `3.5.6/etcd`, `3.5.6/etcdctl`.
