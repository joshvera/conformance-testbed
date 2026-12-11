# Batching, async persistence, storage errors, two-entry proposals (run 47998990380)

The 79 mutants the 11-instance matrix (results/matrix11) left unkilled by D, walked on five
instances: wide_batch, wide_fetch, wide_persist, wide_multi, wide_snap (with snap_unavailable).
10 seeds x 10 strict weighted walks, views on, two seeds per instance; spock a058ad7 + weight
patch; testbed beacd70. Clean measure: 100 walks pass, 8.5 s per walk.

`scored.json`: mutant -> [status, D base verdict]. Shard 12 (131, 191) ran into the job's 6 h
timeout with no log: 131 hangs the driver (not counted, eval/RULE.md); 191's result was lost with it.

- Killed (15): 048, 064, 120, 126, 127, 128, 129, 130, 132, 139, 145, 196, 360, 449, 450.
- Unknown (driver errors, the 8-mutant class): 094, 117, 122, 418, 423, 488, 489.
- 201 passed here (killed by a local wide_snap walk, seed-dependent); 198 changes a log line only.
- 131 makes try_batching loop forever (the driver hangs, so the shard timed out); 191 was killed
  in 12 of 12 local strict walks on wide_multi but has no GitHub result.
