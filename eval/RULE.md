# Evidence program, run 3a: the pre-registered rule

This file is committed with the frozen mutant sets (`eval/mutants/`) and before any run of
the full eval. Nothing in it changes after a run's results are seen. Run 3a may only
**shortlist**: it decides which families and write operators the Phase 2 goal model ports.
Nothing moves off trunk on 3a; run 3b (same rule, the new engine, after Phase 2) does that.

Source: plan "test-generation trunk to 5/5", section "Evidence program", and workstream W4
(`/mnt/project-files/spock-testgen/5of5-workstreams.md`). Where the plan left a number or a
reading open, it is fixed here, marked **(fixed here)**.

## The question

For each family of generated tests (`--cover actions`, `guards`, `writes`, `conditions`) and
each write operator: what does it catch that the default tier misses, given the same time?

## Targets and mutant sets

Josh (Dec 6) asked for a suite that is faster and more varied than Multi-Paxos and Raft, which
cost about 200 s and 12 s per strict walk. The decision now pools many fast targets; the
first version of this rule (two protocols deciding) never ran.

- **Machine mutants (decide).** cargo-mutants 27.1.0, default operators, no exclusions, on each
  target's implementation file alone (driver crates are test adapters and are not mutated).
  Frozen with ids `TARGET-NNN` in `eval/mutants/TARGET.json`, with cargo-mutants' diffs.
  Non-trivial = compiles under `cargo mutants --check`; a mutant that compiles there but not as
  the eval test is recorded `unviable`.

  | target | file | states (cover model) | listed | compile | tier |
  |---|---|---|---|---|---|
  | ring (Hughes's circular buffer) | consensus/src/ring.rs | 48 | 34 | 34 | small |
  | circbuf | consensus/src/circbuf.rs | 26 | 31 | 31 | small |
  | unrelated | consensus/src/unrelated.rs | 29 | 14 | 14 | small |
  | memref | consensus/src/memref.rs | 138 | 18 | 17 | small |
  | alternating bit | consensus/src/abp.rs | 228 | 41 | 25 | small |
  | two-phase commit | consensus/src/two_phase.rs | 288 | 22 | 16 | small |
  | Paxos | consensus/src/paxos.rs | 3,921 (walks: 185,369) | 40 | 32 | medium |
  | inbox poller | consensus/src/inbox.rs | 2,785,409 | 43 | 35 | large |
  | snapshot-isolation KV store | consensus/src/kvs.rs | 3,409,605 | 33 | 28 | large |
  | **pool** | | | 276 | **232** | |

  The pool is sufficient: at least 200 compiling mutants over at least 8 targets **(fixed
  here)**. alternating bit, two-phase commit and the KV store were ported from the spock
  corpus for this eval (their implementations were written before any mutant ran).
- **Confirmation tier (never decides):** Multi-Paxos (73 compiling) and Raft (68), frozen in
  `eval/mutants/`. Run only for a family or operator the pool shortlists, to see whether it
  holds on a large protocol.
- **Hand-seeded mutants (describe only):** `cargo xtask mutants`' sets, frozen in
  `eval/mutants/TARGET-seeded.json`. Co-designed with the criteria; reported, never counted.
- **Excluded:** lossy Paxos, whose model hides actions, so strict probing is not exact on it.

## Tiers

All tiers replay against the implementation through the driver, strictly: each input of the
run, then every input tried in every state the run reaches (`Action::all()` of the cover model; Raft: `tests/replay.rs`'s `every_input`, which depends
on the observed state). A refused input fails when the model enables it; a taken one must be a
step of the model. **Family witnesses get this same probing**, so a family is compared with
the default on its input sequences alone **(fixed here)**.

- **Default: walks + strict.** 10 seeds, 0 to 9. Seed `s` walks `spock walk --seed
  s*1000000+k` for `k = 0, 1, ...`, at most 60 steps each, on the walk model (Paxos
  `three_ballots`, every other target its cover model). Base budget: **10 walks per seed**
  **(fixed here)**. A seed stops at its first failing walk.
- **Walks (reported only):** the same first 10 walks per seed, inputs alone, no probes, not
  strict.
- **+ actions, + guards, + writes, + conditions:** each family's witnesses from `spock check
  --cover FAMILY --json` on the cover model (Paxos `three_acceptors`, two-phase commit
  `three_rms`, Raft `three`, every other target `small`), generated once on the clean implementation by spock at joshvera/spock
  `29aafd168ecec03ec38676c3f18f161478192969`, frozen in `eval/witnesses/PROTOCOL/`. Each family
  is measured alone against the default, not stacked on another family. Writes are grouped
  per operator (`op` in the JSON: `writes:keep-old`, ...).

## Kill

A replay kills a mutant when its verdict is a failure or the implementation or driver panics.
A harness or `spock` error is not a kill; a walk that errors makes the default's result on
that mutant unknown, and the mutant is not counted. A mutant run that exceeds 5 times its
clean cost plus 300 s is stopped and reported `timeout`; a run whose test process fails
outside a replay is `crashed`. Neither is counted **(fixed here)**.

## Budget

From the clean run (`cargo xtask eval measure`, everything on one thread):

- `t_walk`: mean seconds of one default walk.
- `T_f` for a family: its generation (the `spock check --cover` wall time) plus the replay of
  all its witnesses.
- `T_op` for a write operator: the whole `--cover writes` generation plus the replay of that
  operator's witnesses **(fixed here)**.
- The default's budget against group `g` is `10 + ceil(T_g / t_walk)` walks **per seed**: one
  seed of the default and one run of the family are the two things compared, each repeated
  over 10 seeds **(fixed here)**.

## Decision rule

- A mutant is a **counted kill** for group `g` when: its run finished; some witness of `g`
  kills it; no seed of the default kills it within `10 + ceil(T_g / t_walk)` walks; and a hand
  triage marks it `real`.
- **Triage** (`eval/triage.json`): `real` when the mutant changes behaviour a user of the
  implementation can observe through its API (a step taken, refused, or with a different
  effect). `not_behavioural` when the failure comes from the harness or driver rather than
  the mutated behaviour. Equivalent mutants are not triaged: the rule has no denominators.
- A **family** (guards included) is shortlisted with **at least 4 counted kills in the pool,
  from at least 3 targets, with no target supplying more than half** of them **(fixed here)**.
- A **write operator** is shortlisted with **at least 2 counted kills from at least 2
  targets** **(fixed here)**.
- Everything else is "not shortlisted" in 3a. The report gives counted kills by tier (small,
  medium, large) beside the decision, so a family that wins only on large state spaces shows
  as such; the tiers do not change the decision.
- A shortlisted family or operator is then run on the confirmation tier (Multi-Paxos, Raft);
  its result is reported with the shortlist and does not remove it.
- Seeded mutants and the walks tier are reported beside the decision.

## Output

`cargo xtask eval report` regenerates `eval/report.md` from the frozen sets, `eval/measure/`,
`eval/runs/` and `eval/triage.json`, and applies the rule. The report and its data are copied
to the project's research reports.

## Disclosure

Before the first version of this file was written, the harness was smoke-tested at 2 seeds x 1 walk on five
mutants (paxos-000, paxos-007, raft-010, raft-030, raft-050): each was killed by the default
and every family, or did not compile. Those runs were deleted; the numbers above were fixed
from clean timings only (a strict walk takes about 12 s on Paxos and Raft and about 200 s on
Multi-Paxos), not from kill data. For this version, each new target was smoke-measured on its
clean implementation (2 seeds x 2 walks: 0.1 to 2 s per walk on the small tier, 1.7 s on the
inbox, 35 s on the KV store); no mutant of the pool has run.
