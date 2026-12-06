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

## Mutant sets

- **Machine mutants (decide).** cargo-mutants 27.1.0, default operators, no exclusions, on the
  implementation file alone: Paxos `crates/consensus/src/paxos.rs`, Multi-Paxos
  `crates/consensus/src/multipaxos.rs` (both this repo at 112975b), Raft
  `crates/raft/src/lib.rs` in joshvera/raft-vote-testbed (44cd7d2). Driver crates are test
  adapters and are not mutated **(fixed here)**. Frozen with ids `PROTOCOL-NNN` in
  `eval/mutants/PROTOCOL.json`, with cargo-mutants' diffs.
- **Non-trivial = compiles** under `cargo mutants --check` **(fixed here)**. Counts:

  | protocol | listed | compile | status |
  |---|---|---|---|
  | Paxos | 40 | 32 | insufficient (< 50): reported, never decides |
  | Multi-Paxos | 103 | 73 | sufficient |
  | Raft | 84 | 68 | sufficient |

  A mutant that compiles under `--check` but not as the eval test is recorded `unviable`.
- **Hand-seeded mutants (describe only):** `cargo xtask mutants`' Paxos and Multi-Paxos sets,
  frozen in `eval/mutants/PROTOCOL-seeded.json`. Co-designed with the criteria; reported
  separately, never counted.
- **Blind LLM-written bugs (describe only):** not part of 3a; would be reported only.

## Tiers

All tiers replay against the implementation through the driver, strictly: each input of the
run, then every input tried in every state the run reaches (Paxos and Multi-Paxos:
`Action::all()` of the cover model; Raft: `tests/replay.rs`'s `every_input`, which depends on
the observed state). A refused input fails when the model enables it; a taken one must be a
step of the model. **Family witnesses get this same probing**, so a family is compared with
the default on its input sequences alone **(fixed here)**.

- **Default: walks + strict.** 10 seeds, 0 to 9. Seed `s` walks `spock walk --seed
  s*1000000+k` for `k = 0, 1, ...`, at most 60 steps each, on the walk model (Paxos
  `three_ballots`, Multi-Paxos `small`, Raft `three`). Base budget: **4 walks per seed**
  **(fixed here)**. A seed stops at its first failing walk.
- **Walks (reported only):** the same first 4 walks per seed, inputs alone, no probes, not
  strict.
- **+ actions, + guards, + writes, + conditions:** each family's witnesses from `spock check
  --cover FAMILY --json` on the cover model (Paxos `three_acceptors`, Multi-Paxos `small`,
  Raft `three`), generated once on the clean implementation by spock at joshvera/spock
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
- The default's budget against group `g` is `4 + ceil(T_g / t_walk)` walks **per seed**: one
  seed of the default and one run of the family are the two things compared, each repeated
  over 10 seeds **(fixed here)**.

## Decision rule

- A mutant is a **counted kill** for group `g` when: its run finished; some witness of `g`
  kills it; no seed of the default kills it within `4 + ceil(T_g / t_walk)` walks; and a hand
  triage marks it `real`.
- **Triage** (`eval/triage.json`): `real` when the mutant changes behaviour a user of the
  implementation can observe through its API (a step taken, refused, or with a different
  effect). `not_behavioural` when the failure comes from the harness or driver rather than
  the mutated behaviour. Equivalent mutants are not triaged: the rule has no denominators.
- A **family** (guards included) is shortlisted with **at least 2 counted kills in each of at
  least 2 protocols** whose set is sufficient. With Paxos insufficient, that means Multi-Paxos
  and Raft both.
- A **write operator** is shortlisted with **at least 2 counted kills**, counted over the
  sufficient protocols.
- Everything else is "not shortlisted" in 3a. Paxos kills, seeded mutants and the walks tier
  are reported beside the decision.

## Output

`cargo xtask eval report` regenerates `eval/report.md` from the frozen sets, `eval/measure/`,
`eval/runs/` and `eval/triage.json`, and applies the rule. The report and its data are copied
to the project's research reports.

## Disclosure

Before this file was written, the harness was smoke-tested at 2 seeds x 1 walk on five
mutants (paxos-000, paxos-007, raft-010, raft-030, raft-050): each was killed by the default
and every family, or did not compile. Those runs were deleted; the numbers above were fixed
from clean timings only (a strict walk takes about 12 s on Paxos and Raft and about 200 s on
Multi-Paxos), not from kill data.
