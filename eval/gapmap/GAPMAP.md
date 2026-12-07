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
Mutants and kills: `eval/raftrs/coverage.json` (A = raft-rs's tests with trace validation, D =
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
the walks execute and 181 charged to frontiers, the same 53 and the same 165 unreached + 16
walk-shape mutants as `COVERAGE.md`'s 60-step column. (Four of `COVERAGE.md`'s 185 are charged
to no frontier: helpers whose call sites the regex can't find.)

## Check 2: knock-outs on Multi-Paxos

`knockout.py` deletes one alternative of `next` from `specs/multipaxos/multipaxos.spock` and
drops that action from the probes, so the model is narrower than the implementation the way a
model is that never modelled a feature. Walks: 5 seeds x 10 walks x 60 steps
(`crates/drivers/multipaxos/tests/coverage.rs`). Reference: the full model's walks. Truth: the
method the dropped action's driver method calls.

| dropped action | truth | frontiers | gap lines | rank of truth | share of gap lines |
|---|---|---|---|---|---|
| become_leader | become_leader | 26 | 108 | 1 | 0.17 |
| handle_prepare | on_prepare | 25 | 86 | 2 | 0.13 |
| handle_prepare_replies | on_prepare_replies | 18 | 84 | 1 | 0.27 |
| take_new_request | take_request | 12 | 69 | 1 | 0.32 |
| handle_accept | on_accept | 8 | 39 | 1 | 0.46 |
| handle_accept_replies | on_accept_replies | 5 | 26 | 1 | 0.62 |
| handle_commit_notice | on_commit_notice | 1 | 13 | 1 | 1.00 |

6 of 7 at rank 1. This is a sanity check, not evidence for the frontier attribution: a list of
uncovered functions by size passes it too. It also shows a real limit: dropping an early
action leaves every later action's code unreached as well, and the map reports each as its own
frontier (`handle_prepare`: `on_accept` outranks the truth). Coverage cannot see that one gap
causes another through state.

## Check 3: raft-rs, before and after the hand widening

The raft-rs thread widened `small` to `wide` by hand (ticks as an input, `CHECK_QUORUM` and
lease, `MAX_UNCOMMITTED = 2`, one entry per append) without seeing this map. The map's
features on D's own walks, and how many of each feature's stake mutants are still unreached
under weighted walks on `small`, and uniform and weighted walks on `wide` (all 10 seeds x 10
walks x 60 steps; weights as in that thread, plus `tick=4` on `wide`):

| rank | feature (test words) | key functions | stake | small, weighted | wide, uniform | wide, weighted |
|---|---|---|---|---|---|---|
| 1 | group commit | assign_commit_groups, check_group_commit_consistent | 20 | 20 | 20 | 20 |
| 2 | timeout randomized | tick, election_timeout | 17 | 17 | 2 | 2 |
| 3 | read index (option released) | pending_read_count, take_get_entries_context | 16 | 16 | 16 | 16 |
| 4 | read index, conf (postponed remove) | release_pending_read_index_messages, post_conf_change | 15 | 15 | 11 | 11 |
| 5 | uncommitted entries | maybe_increase/reduce_uncommitted_size | 13 | 13 | 0 | 0 |
| 6 | snapshots (postponed async snap) | apply_snapshot, step_follower | 10 | 10 | 10 | 10 |
| 7 | snapshots (request snap) | maybe_send_append | 8 | 8 | 8 | 8 |
| 8 | propose direct advance | should_bcast_commit | 8 | 8 | 8 | 8 |
| 9 | inflight buffers | inflight_buffers_size | 7 | 7 | 7 | 7 |
| 14 | dueling / commit by vote | maybe_commit_by_vote | 4 | 0 | 4 | 0 |
| 16 | check quorum | step (in_lease) | 4 | 4 | 0 | 0 |
| 17-20 | commit by vote, append responses, transfer | maybe_commit_by_vote, handle_append_response | 10 | 0 | 9 | 0 |

Stake mutants unreached: 181 (small, uniform), 165 (small, weighted), 144 (wide, uniform), 128
(wide, weighted). The features the widening targeted closed (ticks 17 -> 2, uncommitted
13 -> 0, check quorum 4 -> 0); the ones it left out did not move (group commit, read index,
snapshots); and walk shape alone (weights, no widening) closed the features the map ties to
`maybe_commit_by_vote`, append responses and transfer (ranks 14, 17-20). The map predicted, per feature, what the widening would bring into reach.

Ranking against the hand choice: of the hand picks, ticks and the uncommitted limit are in the
map's top 5; check quorum is rank 16 (4 mutants); one-entry appends has no feature of its own
(its frontier, `batch_append`, sits in a broad group). The map would have put **group commit**
(20) and **read index** (about 34 over three groups) first. The hand picks are cheaper to model
(constants and a `tick` input against new message kinds and state), which the map does not
price.

Next, by the map on `wide` (weighted): group commit 20, read index about 34, snapshots about 27
(split over 3 to 4 groups), inflight buffers 7, async log fetch 7. Reached but not killed grew
from 53 to 110: widening raises reach, and whether reach turns into kills is the all-mutant run
on `wide`, and the driver-observability question.

## Limits

- Feature groups split one concept over several groups (read index, snapshots) or merge two
  (Jaccard 0.3 merges read index with conf changes, because tests exercise them together).
  Labels from test names are rough ("option released not"). Both are the agent's part.
- Call sites are found by name; a frequently used short name (`len`, `count`) spreads a little
  stake over unrelated frontiers. Charging is split evenly over call sites.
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
python3 eval/gapmap/knockout.py --bin MULTIPAXOS_COVERAGE_EXE --out ko
```

`mutants.json` is `coverage.json`'s counted mutants as `{id, file, line, col, how, ref_kill,
walk_kill}`, with `line`/`col`/`how` from its `read_at`. `--alias OLD=NEW` reads coverage built
in another checkout (the `wide` runs) against this one's sources. Results: `eval/gapmap/raftrs/`
(features, top 60 frontiers per config, `compare.txt`) and `knockout.json`; full maps and
per-test coverage in the project files, `eval-raftrs/gapmap/`.
