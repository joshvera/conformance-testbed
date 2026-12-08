# Model-gap map: what to model next, from implementation coverage

Purpose: given the implementation's coverage under a model's own tests (Spock walks and
probes) and under a reference workload (the system's own test suite), say which parts of the
system the model leaves out, which decision in the code each missing part hangs off, and rank
the parts by what is at stake (mutants the reference kills and the walks miss, else lines).
Scope: Rust targets with LLVM source-based coverage. The tool is exact and deterministic;
naming a feature well and judging what it costs to model belongs to an agent (Spockular).

Versions: tikv/raft-rs 975ce71 as vendored here (with the #511 and #597 fixes); spock
f1a3448 for model `small`; spock PR 76 (a058ad7) plus `eval/raftrs/spock-walk-weight.patch`
for model `wide` (conformance-testbed 761087d, branch claude/project-thread-3g3305).
The raft-rs experiment (`specs/raftrs`, `crates/drivers/raftrs`, `vendor/raft-rs`, `eval/raftrs/`)
is not on main: its inputs are on branches claude/project-thread-3g3305 (models, driver, `wide`
kills) and claude/project-thread-txywa4 (`coverage.py`, `coverage.json`); the results here are
the record. Mutants and kills: `eval/raftrs/coverage.json` (A = raft-rs's tests with trace validation, D =
default walks, as in `eval/raftrs/RULE.md`).

## Method

`gapmap.py` reads two sets of `.profdata`: `--walk` (what the model drives) and `--ref` (what
matters), and the source under `--src`.

1. **Gap regions.** Code regions (LLVM `CodeRegion`, summed over binaries and generic
   instantiations; `#[cfg(test)]` modules dropped) that the walks never execute.
2. **Frontiers.** Each gap region is charged to exactly one frontier:
   - in a function the walks call, the *outermost* unexecuted region holding it; the frontier
     is the decision that opens that region (the `if`, `match` arm or statement around its
     start), the branch the walks never take;
   - in a function the walks never call, the frontiers of its call sites in the source,
     recursively, split evenly; executed call sites are skipped (they call another function of
     that name);
   - with no call site left, the function itself is an `entry` frontier: an API the driver
     never calls (`RawNode::tick`, `RawNode::request_snapshot`).
3. **Concepts.** Identifiers in a frontier's decision (message kinds, config flags, enum
   variants, fields, calls), each marked by whether the spec or the driver mentions it.
4. **Stake.** Mutants the reference kills and the walks miss whose code lies in the
   frontier's regions (read at the mutant's position as `coverage.py` reads it), then
   reference-covered lines. A stake mutant whose code the walks execute is not a width gap;
   it is listed as `reached_unkilled` (observation or infection, Gap 4's 53).
5. **Features.** `pertest.py` records each reference test's regions. A frontier's tests are
   those executing any region charged to it. Frontiers, in stake order, join the first group
   whose seed frontier's tests overlap theirs by Jaccard >= 0.5 (software reconnaissance:
   code that the same tests exercise belongs to the same feature). A group is labelled by
   the test-name words most over-represented in its tests.

Cost: on raft-rs, 22 s per map (llvm-cov export dominates) and 3 minutes once for per-test
coverage of 259 tests.

## Check 1: it reproduces Gap 4's split

On D's walks (uniform, 60 steps), the 238 mutants A kills and D misses split into 53 whose code
the walks execute and 185 charged to frontiers (charges sum to 185.0; no region is lost), the
same 53 reached and 167 unreached + 18 walk-shape as `COVERAGE.md`'s 60-step column. This
checks the plumbing (same profiles, same mutant positions), not the attribution.

## Check 2: knock-outs on Multi-Paxos

`knockout.py` deletes one alternative of `next` from `specs/multipaxos/multipaxos.spock` and
drops that action from the probes, so the model is narrower than the implementation the way a
model is that never modelled a feature. Walks: 5 seeds x 10 walks x 60 steps
(`crates/drivers/multipaxos/tests/coverage.rs`). Reference: the full model's walks. Truth: the
method the dropped action's driver method calls. Baseline: functions ranked by the
reference-covered lines the walks miss.

| dropped action | truth | frontiers | gap lines | rank of truth | baseline rank |
|---|---|---|---|---|---|
| become_leader | become_leader | 26 | 108 | 1 | 2 |
| handle_prepare | on_prepare | 25 | 86 | 2 | 5 |
| handle_prepare_replies | on_prepare_replies | 18 | 84 | 1 | 1 |
| take_new_request | take_request | 12 | 69 | 1 | 1 |
| handle_accept | on_accept | 8 | 39 | 1 | 1 |
| handle_accept_replies | on_accept_replies | 5 | 26 | 1 | 1 |
| handle_commit_notice | on_commit_notice | 1 | 13 | 1 | 1 |

These units are too easy to tell the map from the baseline: the map's edge on the first two
rows is helpers charged to their caller, by a margin of half a line on `become_leader`. They
also show a real limit: dropping an early action leaves every later action's code unreached
as well, and the map reports each as its own frontier (`handle_prepare`: `on_accept` outranks
the truth). Coverage cannot see that one gap causes another through state.

An eighth unit, `MAX_BALLOT = 1`, is invalid: it breaks the model's `max_ballot_assumption`,
so every walk is empty. The map still answered confidently ("`on_accept`, `on_prepare`: entry
never called"). A map over empty or near-empty walks should refuse; it does not yet.

## Check 3: raft-rs, before and after the hand widening

The raft-rs thread widened `small` to `wide` by hand (ticks as an input, `CHECK_QUORUM` and
lease, `MAX_UNCOMMITTED = 2`, one entry per append) without seeing this map. The map's features
on D's own walks, labelled by the functions their stake mutants sit in, and how many of each
feature's stake mutants are still unreached under weighted walks on `small`, and uniform and
weighted walks on `wide` (10 seeds x 10 walks x 60 steps; weights as in that thread, plus
`tick=4` on `wide`). Every feature with stake is in the table (ranks 21+ grouped).

| rank | test words | stake mutants' functions | stake | small, weighted | wide, uniform | wide, weighted |
|---|---|---|---|---|---|---|
| 1 | group commit | check_group_commit_consistent 7, enable_group_commit 5, assign_commit_groups 4, apply_to_current_term 3 | 20 | 20 | 20 | 20 |
| 2 | timeout randomized | tick_heartbeat 10, tick_election 3, pass_election_timeout 2, election_timeout 2 | 17 | 17 | 2 | 2 |
| 3 | lease option bounded | try_batching 6, step_leader 5, pending_read_count 4 | 16 | 16 | 16 | 16 |
| 4 | postponed remove lease | handle_ready_read_index 5, step_leader 2, check_quorum_active 2, release_pending_read_index_messages 2 | 15 | 15 | 11 | 11 |
| 5 | uncommitted entries | maybe_increase_uncommitted_size 8, maybe_reduce_uncommitted_size 4, uncommitted_size 2 | 14 | 14 | 0 | 0 |
| 6 | async postponed snap | restore 8, handle_snapshot 1, step_follower 1 | 10 | 10 | 10 | 10 |
| 7 | snapshot request snap | prepare_send_snapshot 5, maybe_send_append 2, on_persist_snap 1 | 8 | 8 | 8 | 8 |
| 8 | propose direct advance | step_leader 5, has_pending_conf 3 | 8 | 8 | 8 | 8 |
| 9 | (broad) | inflight_buffers_size 6, maybe_free_inflight_buffers 1 | 7 | 7 | 7 | 7 |
| 10 | newer logs slow | handle_unreachable 2, step_leader 2, handle_snapshot_status 2, handle_append_response 1 | 7 | 6 | 7 | 6 |
| 11 | lease option released | commit_to_current_term 3, release_pending_read_index_messages 2, step_leader 2 | 7 | 7 | 7 | 7 |
| 12 | async group newer | load_state 7 | 7 | 7 | 7 | 7 |
| 13 | request change snapshot | request_snapshot 5, send_request_snapshot 1 | 6 | 6 | 6 | 6 |
| 14 | dueling direct advance | maybe_commit_by_vote 4 | 4 | 0 | 4 | 0 |
| 15 | advance request raw | commit_apply_internal 4 | 4 | 4 | 4 | 4 |
| 16 | disruptive check quorum | step 4 | 4 | 4 | 0 | 0 |
| 17 | postponed released not | has_unapplied_conf_changes 3 | 3 | 0 | 3 | 0 |
| 18-20 | commit by vote, append responses | maybe_commit_by_vote 6, handle_append_response 2 | 8 | 0 | 8 | 0 |
| 21+ | 16 other groups | | 20 | 17 | 18 | 16 |

Stake mutants unreached: 185 (small, uniform), 166 (small, weighted), 147 (wide, uniform), 128
(wide, weighted); widening closed 38 that weights alone did not, and opened none. The features
the widening targeted closed (ticks 17 -> 2, uncommitted 14 -> 0, check quorum 4 -> 0, and
the check-quorum part of rank 4); the ones it left out did not move (group commit, read index,
snapshots, `load_state`); weights alone closed the `maybe_commit_by_vote` and append-response
features. This is consistent with the map, not a forecast: the comparison was made after the
widening, and the feature threshold was fixed after the `wide` profiles existed.

**Baseline.** Grouping the same stake mutants by the function they sit in does as well on this
check: of the 166 unreached on `small` (weighted), 149 sit in function groups that close all
or nothing under widening, against 134 for the map's features. The per-function top 4
(`step_leader` 17, `tick_heartbeat` 10, `maybe_commit_by_vote` 10,
`maybe_increase_uncommitted_size` 8) also surfaces ticks and the uncommitted limit. What the map
adds on raft-rs is aggregation across functions (group commit, 20 over 5 functions, is one
feature; 36 groups against 53 functions) and the frontier decision with its concepts; its
grouping also mixes concepts (rank 3 is batching plus read index).

Ranking against the hand choice: ticks and the uncommitted limit are in the map's top 5; check
quorum is split over ranks 4 and 16; one-entry appends has no feature of its own. The map would
have put **group commit** (20) first, then read index (spread over ranks 3, 4 and 11). The hand
picks are cheaper to model (constants and a `tick` input against new message kinds and state),
which the map does not price.

Next, by the map on `wide` (weighted): group commit 20, read index, snapshots (restore,
`prepare_send_snapshot`, `request_snapshot`: 24), `load_state` 7, inflight buffers 7, batching
(`try_batching`) 6. 110 stake mutants are now reached by the `wide` walks; their kill status on
`wide` is not measured here (the all-mutant run on `wide` is the raft-rs thread's).

## Check 4: what coverage cannot see (killing tests, pinned config)

A Fable review of the raft-rs residue (`research/reports/Covering the raft-rs residue (Fable
review).md`) ran raft-rs's tests on each reached survivor and found most "code runs, state
never changes" mutants are width one level down: shared code runs, but the feature or `Config`
value that would make the mutant differ is missing, so the mutant is equivalent under the
model. Line coverage charges those mutants to no feature. Two additions:

- `killtests.py` records, per stake mutant, the reference tests that kill it (all 238: about
  45 minutes sequentially on 4 cores, two timeouts, one diff that does not apply). With
  `--kills`, `gapmap.py` groups stake mutants by their three most specific killing tests
  (fewest other kills; `test_progress_committed_index` kills 143 and says nothing), reached or
  not, and lists each group's unreached and reached members.
- `--pinned CONFIG_RS DRIVER_RS` lists the `Config` fields the driver never varies (literal or
  default), and tags a stake mutant when a pinned field appears within 8 lines of it (the
  whole body for a function-value mutant) **and** in the body of a test that kills it.

On `wide` with weighted walks, against the `wide` all-mutant run (`results/wide/kills.json` on
claude/project-thread-3g3305 at 7dc9b83: 165 stake mutants, 128 unreached, 37 reached):

- **Pinned config:** 22 stake mutants are tagged, 7 of them reached: raftrs-417
  (`disable_proposal_forwarding`), 461 (`skip_bcast_commit`), 274 and 257 (`check_quorum`),
  166 and 334 (`read_only_option`), 006 (`max_uncommitted_size`). The review found 417, 461
  and 274 by hand; it also names 108, which the tag misses (its field is not near the code).
- **Killing-test areas** (groups merged by hand by test-name theme, the agent's step):

| area | stake | unreached | reached (runs, not killed) |
|---|---|---|---|
| conf changes | 33 | 16 | 17 (incl. 173, 174, 307-311, 381-388) |
| read index | 32 | 29 | 3 (108, 166, 334) |
| snapshots | 31 | 30 | 1 |
| group commit | 20 | 20 | 0 |
| batching and flow control | 17 | 15 | 2 |
| restart and pagination | 6 | 6 | 0 |
| check quorum, ticks | 5 | 3 | 2 (257, 274) |
| skip bcast commit | 3 | 2 | 1 (461) |
| fast log rejection | 2 | 0 | 2 (318, 319: the review's two aiming cases) |
| proposal forwarding | 1 | 0 | 1 (417) |
| uncommitted | 1 | 0 | 1 (006) |
| other (driver errors, observation, multi-entry proposals) | 14 | 7 | 7 |

Conf changes move from invisible to first: 17 of the 37 reached mutants die only in tests that
change membership. Of the 37 reached, 24 fall in a killing-test group that also holds
unreached mutants, so the feature that reaches the one also infects the other. The areas
agree with the review's hand counts (conf changes about 30, read index about 34, snapshots
about 27, group commit 17).

## Limits

- Feature groups split one concept over several groups (read index, snapshots) or merge two
  (Jaccard 0.3 merges read index with conf changes, because tests exercise them together).
  Labels from test names are rough ("option released not"). Both are the agent's part.
- Call sites are found by name; a frequently used short name (`len`, `count`) spreads a little
  stake over unrelated frontiers. Charging is split evenly over call sites. Features group by
  a frontier's seed only (order-dependent), from the union of tests over all its charged
  regions.
- One run per config; no variance over seeds.
- Decisions are read from source text around the region start, so a few heads are a block's
  tail rather than its condition.
- The map ranks by stake only. It does not estimate the cost of modelling a feature.
- Coverage cannot tell which gap causes another (Check 2), nor split reached-but-unkilled
  mutants into never infected and unobserved (that needs a state diff).

## Reproduce

```
RUSTFLAGS="-C instrument-coverage" CARGO_TARGET_DIR=T cargo test --release -p raft -p raft-harness   # LLVM_PROFILE_FILE=ref/%p-%m.profraw
llvm-profdata merge -sparse -o ref.profdata ref/*.profraw
python3 eval/gapmap/pertest.py --bin T/release/deps/raft-* T/release/deps/tests-* --src vendor/raft-rs/src --out pertest.json
python3 eval/raftrs/coverage.py run --bin COVERAGE_EXE --steps 60 --out walks   # then merge walks/s60/seed*/merged.profdata
python3 eval/gapmap/gapmap.py --walk COVERAGE_EXE=walks.profdata \
    --ref T/release/deps/raft-*=ref.profdata T/release/deps/tests-*=ref.profdata \
    --src vendor/raft-rs/src --spec specs/raftrs/raftrs.spock --driver crates/drivers/raftrs/src/lib.rs \
    --mutants mutants.json --pertest pertest.json --json gap.json
python3 eval/gapmap/killtests.py --copy SCRATCH_COPY --mutants eval/mutants/raftrs.json --ids ... --out kills.jsonl
#   then gapmap.py ... --kills kills.jsonl --pinned vendor/raft-rs/src/config.rs crates/drivers/raftrs/src/lib.rs \
#                      --tests-src vendor/raft-rs/harness/tests vendor/raft-rs/src
python3 eval/gapmap/knockout.py --bin MULTIPAXOS_COVERAGE_EXE --out ko
```

`mutants.json` is `coverage.json`'s counted mutants as `{id, file, line, col, how, ref_kill,
walk_kill}`, with `line`/`col`/`how` from its `read_at`. `--alias OLD=NEW` reads coverage built
in another checkout (the `wide` runs) against this one's sources. Results: `eval/gapmap/raftrs/`
(features, top 60 frontiers per config, `compare.txt`) and `knockout.json`; full maps and
per-test coverage in the project files, `eval-raftrs/gapmap/`.
