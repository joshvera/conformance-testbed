# Deep, fast eval targets

**Purpose.** The evals keep falling back on Multi-Paxos, Paxos and Raft: they are slow
(a Multi-Paxos walk took about 200 s before peek), agents know them well, and the small
targets (kvs, inbox, abp, ring, circbuf, unrelated, memref) are shallow: 100 walks reach
every cover goal. This directory proposes criteria for new targets, records what eight
candidate specs measured, and holds two prototypes with implementations, drivers and
frozen mutant pools.

**Scope.** These targets are for a round after 3c (a 3d or a confirmation run under the
same frozen rule). They stay out of 3c: `Protocol::pooled` is false for them, and their
mutant pools, measures, reach tables and weights live here, not in `eval/mutants`,
`eval/measure`, `eval/reach` or `eval/weights`.

## Criteria

Each criterion has a check that can be measured.

1. **Rare goals in at least two families.** A goal is *rare* when no default arm (D60,
   D300, W60 as `reach.py` picks it) reaches it in 30 or more of 100 clean walks. This
   includes goals that no walk reaches, which `reach.py`'s `gate_min` leaves out and
   `witness_reach.py` counts. 3c's gate is the same bar on the strongest arm.
2. **Rare infection, not just rare goals.** A mutant behind a rare goal is often visible in
   many more states than the goal itself, so walks still kill it (see Results). A useful
   target needs implementation code whose wrong behavior shows only in rare states. The
   measure is the default arm's per-walk kill rate on the frozen pool. For a mutant to
   survive a seed of about 16 walks, that rate has to be about 2% or less.
3. **Headroom.** The default arm kills well under 100% of the compiling cargo-mutants pool
   on 10 seeds.
4. **Fast.** Every cover family generates in under 30 s, a clean strict walk with probes
   takes under 2 s with peek, and a whole mutant run takes under a minute.
5. **Not recallable.** The design is a bespoke combination of policies with no public spec
   or textbook model that an agent could reproduce from the name alone.
6. **Depth is a constant.** A derived model (`model deep { ..small; const X = .. }`) makes
   the target deeper. The types stay the same, so one driver serves every model: use
   `0..N` ranges rather than atom sets for anything a constant scales.
7. **Shape.** The set should go beyond consensus: storage engines, lock managers,
   allocators, schedulers, admission control, reclamation and CRDTs, and concurrent lanes
   (see Concurrency).

## Results

Measured with spock PR 77 (929e0f6) for reach (100 clean walks per scheme, seeds 1000 to
1099). Kill runs used spock test-generation 7ee33c3 with PR 77 merged locally (8100e5a,
not pushed), and this branch with testbed main's session harness (PR 20) merged locally.
"Rare" uses criterion 1: per goal, the best of D60, D300 and the chosen W60.

| spec | model | states | gate (strongest arm, min) | rare: guards / writes / conditions | notes |
|---|---|---|---|---|---|
| `specs/lsm` | small | 80,533 | d300, 19: passes | 0 / 4 / 0 | writes rare in compaction (snapshot straddle); uniform 60-step min 2 |
| `specs/locks` | small | 4,297 | d300, 43: fails | 0 / 0 / 0 | deadlocks are common at 3 transactions over 2 resources |
| `specs/locks` | deep (R = 3) | 105,935 | d300, 25: passes | 0 / 0 / 1 | the rare row is the deadlock victim choice |
| `targets/specs/admit` | small | 207 | d300, 90: fails | 0 / 0 / 0 | corridors of 3 dissolve at 300 steps |
| `targets/specs/admit` | deep | 704 | w60 (goal path), 10: passes | 0 / 2 / 0 | goal-path weights lift its guards to 60 or more |
| `targets/specs/ebr` | small, deep | 2,016 / 15,330 | d300, 100: fails | 0 / 0 / 0 | interleavings of 2 or 3 threads are shallow |
| `targets/specs/buddy` | small | 8,611 | d300, 100: fails | 0 / 0 / 0 | an 8-unit arena fragments on every walk |

`witness_reach.py` also lists 1 or 2 guards goals that no walk reaches on locks, ebr and
buddy. Each is a `short_circuit`-form goal one step from the initial state, which the walk
cover apparently never marks. This looks like a measurement artifact, not depth.

**Prototypes, all clean.** Clean `eval measure` passes (no false alarms). Walks take
0.13 s (locks) and 0.14 s (lsm) on average. Families generate in 0.1 to 0.6 s on locks,
and on lsm in 0.7 to 1.5 s, except writes at 16.6 s for 98 goals.

**Default kill rates on the frozen pools** (cargo-mutants 27.1.0; `mutants/`):
- **locks:** 46 of 53 compile. The default kills all 46 on all 10 seeds, and every family
  kills all 46. Every mutant is visible in the first walk.
- **lsm:** 47 of 49 compile. The default kills all 47 on all 10 seeds. Two of them,
  lsm-004 (`+=` to `-=` on the sequence counter) and lsm-008 (`>=` to `<` on the L0 cap
  check), die by panic on the first walk (subtract overflow, and removing from an empty
  L0); the harness counts a panic as a kill. The mutants in `keep`, behind the rare writes
  goals, die at per-walk rates of 18% (lsm-016: 10 kills in 55 walks, about 9% to 31% at
  95%) to 91%. The rarest writes goal is reached by 2 of 100 uniform walks, but lsm-016 is
  also behind a commoner writes goal (8 of 100 uniform, 42 of 100 at 300 steps), and it
  diverges in other compactions too.
- **Budgets:** a seed walks up to 133 walks on lsm (10 base plus the extra walks bought by
  writes generation at 16.6 s) and 16 on locks.

The prototypes meet criteria 1 (lsm: one family; locks deep: one), 4, 5 and 6. They fail
criteria 2 and 3, as the existing pool does.

## What we learned about depth

- **Interleaving width is not depth.** Random walks mix fast over small, permissive
  interleavings (ebr, locks small, buddy). Making a target concurrent does not by itself
  make it deep.
- **Corridors are cheap rarity that length removes.** A run of k right outcomes, undone
  by any other outcome, takes uniform 60-step walks to 0 or 1 hits in 100, but D300 lifts
  the same goals to 50 or more unless k is about 6 or more. Goal-path weights rescue the
  guards behind corridors (admit deep: 0 under D60, 60 or more under W60).
- **Correlated data through a pipeline lasts longest.** lsm's rarest goals need one key's
  versions to straddle the snapshot across levels at the moment of a compaction. Weights
  are per action, not per argument, so they can't target this, and length helps slowly
  (2 under D60, 19 under D300).
- **Guards are the hard family.** A unique-cause guards goal is a state where exactly one
  `require` fails and the rest hold. It is rare only when the other requires describe a
  deep state, and then goal-path weights tend to find it. None of the five specs here has
  a rare guards goal. Promising forms: requires over per-argument history that weights
  can't steer toward (as in lsm), and enabling conditions whose parts need conflicting
  action mixes (one part needs action A often, another needs A rarely).
- **An exhaustive `any` makes its guards unreachable.** Under `any { {require c; ..},
  {require !c; ..} }`, the other branch always enables the action, so neither branch's
  guards can be a unique cause. Use `if` (its branches become writes goals), or a separate
  action that can refuse, such as `try_lock` (NOWAIT) next to `lock`.
- **Rare goals are not rare kills.** The families aim at goals, and the default only needs
  some infecting state. For headroom, the implementation must keep a rare case's logic
  apart (as real systems often do) so that a wrong version of it shows only there.

## Concurrency

Josh's framing is that walks and covers are two search patterns that might tame
concurrent state spaces together. The data above says interleavings alone don't separate
them at small sizes. What separates them is coordination across lanes: cycles,
all-caught-up conditions, and keyed state that walks spread thinly. F0006's striped store
is the existing example: keyed guard cases caught hot_mask in 21 of 100 seeds, against 0
to 5 for walks. Next designs on this axis:
- **locks under real threads:** one thread per transaction (F0004 lanes), resources as
  keys (F0006 lanes), and the deadlock breaker racing real blocking. The model is already
  per-transaction.
- **lsm with a compaction lane:** background compaction racing reads and snapshot
  release. That is where real LSM bugs live, and it keeps lsm's data-correlated depth.
- **MVCC with optimistic validation** (write skew, validation against concurrent
  commits), and **an op-based CRDT with causal delivery**: keyed, with lanes as
  replicas.

## Running

    SPOCK_BIN=... REACH_OUT=eval/targets/reach WEIGHTS_OUT=eval/targets/weights \
      python3 -I eval/reach.py lsm locks locks_deep admit admit_deep ebr ebr_deep buddy
    SPOCK_BIN=... REACH_OUT=eval/targets/reach python3 -I eval/witness_reach.py lsm locks ...
    cargo test -p lsm-driver -p locks-driver --test replay
    # kill runs: copy mutants/T.json to eval/mutants/ in a scratch worktree, then
    SPOCK_BIN=... cargo xtask eval measure T && cargo xtask eval run T

The frozen pools record source commit 670d6c3, which was this branch's first commit
before a rebase onto 16f27f7. Rebased, it is 6c3ae15, and `crates/consensus/src/lsm.rs`
and `locks.rs` are byte-identical in both.

## Step 0: a guards design with headroom (specs only)

`specs/hints.spock` (model `small`: 4 replicas, digests mod 8; 49,152 states): hinted
handoff, where `truncate_hints` requires hints pending, the lease, no maintenance pause,
and every replica's digest equal to the primary's. Replicas start out of sync, and each
`write` or `deliver` moves one replica's digest by a uniform hash, so "all in sync" is a
coincidence of 4 digests (8^-4 of the states). Action weights cannot change the hash
values, so they change the rate only linearly.

The guards goal of a require is reached in a state where that require alone fails; strict
walks probe every input in every state, so that is also where dropping the require's check
in an implementation infects.

Gates (plan rev 7), measured with spock 0.13.0 (`/tmp/fastbin`, test-generation 7ee33c3
with PR 77) and `screen.py`:

| gate | result |
|---|---|
| 2: cost | guards generation 0.33 s; all three families 2.5 s |
| 3: D60, per walk (3,000 walks) | pending 0.03%, lease 0.13%, paused 0.20% |
| 3: D300, per walk (1,000 walks) | pending 0.10%, lease 1.5%, paused 1.5% |
| 4: W60 | `reach.py` picks uniform; deliver=12 and renew=12: at most 0.40% (D60), 2.6% (D300) |
| 5: rarity (best arm of 100) | guards: pending 0, lease 1, paused 2; writes in `truncate_hints`: 1 each (4 goals) |

Every rate is under the countable bars (about 2.5% D60, about 7% D300) and the B-only
bars. The pending goal is unreached by walks, with a 6-step shortest witness. The fourth
require (in sync alone failing) is reached by every walk, so its check's mutants are not
headroom. The first version started in sync: then the pending goal was reached by 31% of
60-step walks and the lease goal by 1.7%, through returns to the initial state. No
implementation, driver or mutant pool exists yet; gate 2's walk time needs a driver.

### Hinted handoff built (main and control)

The spec moved to `specs/hints/` with `API.md` and `BRIEF.md` (committed first, 0384a52).
`crates/consensus/src/hints.rs` (main) was written once by a separate agent from the spec
and the brief; `hints_control.rs` (control) by another from the spec and the API alone.
`crates/drivers/hints` drives both (`Protocol::Hints`, `Protocol::HintsControl`; the
control's eval test is `eval_control`). Pools, measures and runs are under
`eval/targets/{mutants,measure,runs}`; `source_commit` 670d6c3 is the scratch worktree with
main's peek harness, whose `hints.rs` and `hints_control.rs` are byte-identical to this
branch's.

Clean measure: one D60 walk 0.29 s (mean; control 0.32 s); extra walks per seed: actions 1,
guards 2, writes 9, conditions 1.

| pool | viable | default kills (all 10 seeds) | contested (killed on 1 of 10 seeds) | survivors |
|---|---|---|---|---|
| main | 31 | 30 (27) | 002 `%`→`+` in the digest, 016 lease check inverted, 029 `in_sync` → false | 031 (removes a range assert: equivalent) |
| control | 32 | 32 (29) | 003 `%`→`+`, 019 `==`→`!=` in the in-sync test, 020 a `!` deleted in `truncate_hints` | none |

All six contested mutants die on the same walk (seed 0, walk 1) of about 170, and every
family (actions, guards, writes) kills all of them. They are the infections the design
predicts: each needs every replica in sync.

**Verdict against the plan's criteria:** short of a built target. The main pool has 3
contested headroom mutants; the criteria need 4. cargo-mutants has no operator that
removes an `if` precondition, so the hints-pending and paused checks (`is_empty()`,
`self.paused`) got no guard mutant at all; only the inverted lease check (016) is a
guards-shaped headroom mutant. The control has 3 as well, so this is not headroom by
construction.

For 3c's addendum (reach gate plus rare witness goals for actions and guards): `reach.py`
passes (strongest arm D300, min 1). Actions: `truncate_hints` is reached by 0 of 100 walks
on every arm (shortest witness 7 steps). Guards: 0, 1 and 2 of 100.

## Sketch: rare writes goals in a common action (for an addendum)

`specs/sweep.spock` is hinted handoff with the truncation moved into the body of a periodic
`sweep` action, which every walk takes. When every replica is in sync, the lease is held
and maintenance is not paused, the sweep drops the hints and advances an epoch (`EPOCHS`
2); otherwise it returns the state unchanged. The writes inside that branch are rare
because the data must line up across steps, not because a guard is rare: `sweep` has no
`require`. (98,304 states; writes generation 3.8 s.)

The first sketch put the branch in `deliver(r, w)`, firing when that delivery completes the
sync. Its branch writes were reached by 5.2% of 60-step walks and by 20% or more of
300-step walks. Writes goals, like strict probes, try every input in every state, so the
branch fires from any state one delivery away from sync: about R × (V − 1) times more
states than sync itself. An argument-free action removes that factor.

`FAM=writes screen.py`:

| goals (writes in `sweep`'s branch) | D60, 2,000 walks | D300, 1,000 walks | D60, weights sweep, renew, deliver = 12 |
|---|---|---|---|
| hints dropped, epoch advanced (5 goals) | 0.15% | 1.6% | 0.5% |
| epoch wraps (needs two sweeps in sync; 5 goals) | 0 to 0.05% | 0 to 0.1% | 0.15% |

`reach.py sweep` passes (strongest arm D300, min 1; W60 is uniform). Every other writes
goal is reached by every walk. No implementation exists.
