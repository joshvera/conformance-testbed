# Production monitor experiment (F0021): results

Run Dec 11, 2026 in the cloud container (Linux, 4 clusters at a time). Code: testbed 82a88e0
(`crates/monitor/rnode`, `eval/monitor/*.py`), raft-rs 0.7.0 as vendored on this branch,
vrai F0021 rev 3 (2eec665). Pre-registration: `PREREG.md` (0b9dae6, pushed before any code).
Per-run monitor output: `results/<fault>-<seed>.json`; table: `results/table.md`.

## What ran

- 20 clean runs and 5 runs for each of 18 faults, 40 s each, 3 nodes.
- About 12 `kill -9` restarts and 6 partitions per run.
- Of the 22 F0014 fault names, 16 apply to rnode's persistence path. The other six are not
  reachable, because rnode has no snapshots, compaction or conf changes: `skip_snapshot`,
  `snapshot_then_old`, `compact_minus`, `compact_skip`, `compact_plus` and `conf_skip`.
- Two faults are new: `nosync` (the disk loses unsynced writes) and `apply_uncommitted`.

## The pre-registered rule, applied as written

- **False alarms:** 0 in 20 clean runs.
- **Ordered keys:** 250 restarts across the clean runs were judged, and 0 were
  `undetermined`.
- **Faults the monitors caught in at least 3 of 5 runs, while raft-rs never panicked and the
  driven walks missed them (or have no result):** `append_twice_stale`, `apply_uncommitted`,
  `commit_zero`, `hs_old_commit`, `restart_commit_zero`.

By the letter of the rule the outcome is **Build**.

## What the catches are

Read against what each violation says, the rule's outcome overstates the evidence:

| Fault | Monitor that fired | What the violation is |
|---|---|---|
| `commit_zero`, `hs_old_commit`, `restart_commit_zero` | `load_not_older`, on `commit` only | A stale commit index on disk. Raft treats commit as volatile, and raft-rs recomputes it, so this is not a safety bug. The monitor's property was stricter than Raft needs. These three catches don't count. |
| `append_twice_stale` | `applied_agree`, term only | Replicas applied the same command at an index under different terms (6 vs 7) in 5 of 5 runs. Commands never differed. This is real log corruption that breaks log matching on terms, but no divergence of the state machine was observed. |
| `apply_uncommitted` | `applied_agree` | Replicas applied different commands at the same index, in 5 of 5 runs, with no raft-rs panic. A real safety violation. The fault was written for this experiment, and it is the shape the monitor was designed to catch. |

Things the scores leave out:

- **raft-rs's own assertions caught more than expected.** Every run of `nosync`,
  `restart_fresh`, `restart_truncate`, `append_drop_last`, `append_skip_odd` and `commit_plus`
  panicked.
- **The headline scenario never became a monitor-only catch.** That scenario is a disk losing
  a vote and two leaders following. `one_leader` fired only under `restart_fresh`, which
  panics. `one_vote` fired under `hs_skip`, `nosync`, `restart_fresh` and
  `restart_term_zero`, and each of those is caught by a panic or by the walks.
- **The undetermined-share bar was not really tested.** It is met only because the logs are
  local files read whole. This run says nothing about how many keys a production log pipeline,
  which samples and drops, would leave judgeable. That needs real logs, such as Star's.

## Reading

The monitors raised no false alarm and judged every restart. They found one real
command-level divergence that raft-rs and the walks missed, and one latent log corruption that
the walks missed. Both come from cheap lattice monitors in about 150 lines of Python, with no
engine. The evidence for the F0021 machinery itself is thin:
- the per-key ordered monitors mostly caught non-bugs (`commit`) or faults that raft-rs
  catches;
- the production question, judgeable keys on lossy pipelines, is untested.

## Follow-up: catches through a lossy pipeline (lossy.py, test_monitors.py)

`lossy.py` replays the campaign's own logs for the clean runs and the two real catches through
a simulated shipper, then re-runs the monitors. Lines are dropped, duplicated and swapped
independently; `begin` lines are always kept.

| pipeline | clean false alarms | clean restarts judged | apply_uncommitted caught | append_twice_stale caught |
|---|---|---|---|---|
| perfect | 0 of 20 | 250 of 250 (100%) | 5 of 5 | 5 of 5 |
| dup1%+swap1% | 0 of 20 | 245 of 246 (100%) | 5 of 5 | 5 of 5 |
| drop0.1% | 0 of 20 | 249 of 250 (100%) | 5 of 5 | 5 of 5 |
| drop1% | 0 of 20 | 246 of 248 (99%) | 5 of 5 | 5 of 5 |
| drop1%+dup1%+swap1% | 0 of 20 | 239 of 244 (98%) | 5 of 5 | 5 of 5 |
| drop5% | 0 of 20 | 228 of 242 (94%) | 5 of 5 | 5 of 5 |

**A bug in the script.** The first replay found one: `monitors.py` judged `term_monotone`
across out-of-order and missing lines, which F0021 rev 3 forbids. That gave 1 to 2 false
alarms in 20 clean runs under duplicates and swaps. It also threw away a restart's judgement
on any gap anywhere in the previous incarnation; rev 3 only needs the tail after the last
save. The fixed script follows the stream automaton:
- duplicates and late lines are dropped by a high-water mark;
- no property is judged across a gap;
- `load_not_older` needs only the last save's tail and `prev_last`.

The campaign table is unchanged under the fix. `test_monitors.py` pins the behaviour: it
fails on the old script and passes on the new one.

**What the replay shows:**
- The lattice catches survive 5% loss in every run. A divergence is logged by many lines
  across nodes, so losing a few doesn't hide it.
- Loss never created an alarm, as the lattice argument predicts.
- With `prev_last`, ordered monitors still judge 94% of restarts at 5% loss.

The replay models loss as independent per line. Real pipelines lose bursts and whole
connections, which this does not test.
