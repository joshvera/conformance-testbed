# raft-rs experiment: the pre-registered rule

Committed with the frozen mutant set (`eval/mutants/raftrs.json`, commit ac9c22b) and before
any arm ran on a mutant. Nothing here changes after a mutant result is seen.

## The question

On a real system with steps its tests don't log, does model-generated testing catch bugs
that Specular-style trace validation of the system's own tests misses? Second question, for
the evidence program's run 3b (`eval/RULE.md`, v3): on raft-rs, does any `--cover` family
kill a mutant the default tier (random walks with strict probes) misses in the same time?

## Target

tikv/raft-rs at 975ce71, vendored in `vendor/raft-rs` with two fixes the experiment treats
as correct (#597 from its PR verbatim; #511 by letting a rejected pre-vote carry term 0).
Model: `specs/raftrs/raftrs.spock` (three nodes, priorities 2/2/1, pre-vote; no ticks,
snapshots, conf changes, read index or check_quorum). Driver: `crates/drivers/raftrs`.

## Mutants

- **Machine (decide):** cargo-mutants 27.1.0, default operators, on
  `vendor/raft-rs/src/raft.rs` alone: 501 listed, 490 compile. Every arm runs every
  compiling mutant, including those in code the model leaves out (they count against every
  arm alike).
- **Seeded (reported, never counted):** #511 and #597 put back
  (`eval/mutants/raftrs-seeded.json`).

## Arms

- **A, validation of the system's own tests (Specular's rules).** `cargo test -p raft -p
  raft-harness` (raft-rs's 50 unit, 209 integration and 14 doc tests at 975ce71; PR 597's own
  new test is not included). The test harness's `Network` logs each network's run as a
  `spock trace` log (`harness/src/spock_trace.rs`); `eval/raftrs/arm_a.py` checks each
  against the model whose configuration it ran with (`tests3`, `tests3_pre_vote`, `tests5`,
  `tests5_pre_vote`). Coverage counts only runs that are complete and that a behaviour of the
  model matches entirely (Specular's trace-coverage rule). On the clean code: 119 runs, 23
  match, all 6 actions covered (`campaign`, `beat`, `propose`, `transfer`, `deliver`,
  `drop`), so A's action coverage is 100%.
  A kills a mutant when a test fails (A-tests) or a run that matched on the clean code no
  longer matches or breaks an invariant (A-trace).
- **B, guard cases.** `spock check --cover guards --cases DIR` on `bounded`
  (`--max-distinct 1000000`), each case replayed through the driver with every input probed
  in every state, strictly. This is the `guards` family of `cargo xtask eval`.
- **C = A or B.**
- **D, Spock's default tier.** Seeded random walks of `small` (no bound; `spock walk` takes
  no constraints), at most 60 steps, strict, every input probed in every state: 10 seeds x
  10 walks plus each family's extra walks, as `eval/RULE.md` sets them.
- **Every other `--cover` family** (actions, writes, conditions) as in `eval/RULE.md` v3,
  each against D with D's budget raised by its own cost. `--cover values` is off trunk
  (branch `exp/cover-values`) and not run.

Probes are `Action::all()` (campaign, beat, propose, transfer for every node and target).
`deliver` and `drop` are the network's: enabled exactly when the network holds the message,
in the model and in the driver alike, so probing them can't fail.

A kill, timeout and crash are as in `eval/RULE.md`. Hand triage of counted kills as there.

## Decisions

- **The pitch holds** if B or C kills at least one counted machine mutant that A misses,
  with A's action coverage at least 90% (it is 100%). Reported with the count of such
  mutants, and the converse (mutants A kills that B, and that D, miss).
- **For 3b,** raft-rs's runs go into the pooled report when `cargo xtask eval report` folds
  `eval/runs/raftrs`, under `eval/RULE.md` v3's thresholds; the per-family table also goes
  to the eval thread.
- Seeded #511/#597: reported per arm, never counted.

## Disclosure

Written after building the model and driver against the clean code, and after these clean
observations: 10 strict walks of `small` pass; Arm A's clean numbers above; `--cover guards`
on `bounded` finds 3 goals (the model puts raft-rs's decisions in functions, not `require`s:
only `propose` has guards, and `deliver`/`drop`'s `m in net` goal is cut off by the budget);
`--cover conditions` finds 1; `--cover writes` used more than 15 GB before its search
reached depth 3 and was killed, and in the clean measure ran 34 minutes on 3 cores at 3 GB
without finishing, so the writes family is left out of raft-rs's runs (amended before any
generated-test arm ran on a mutant; Arm A shards had started). Both seeded bugs pass Arm A (checked to validate the runner). No machine mutant
had run in any arm.

## Amendment (Dec 7, 2026): unmodelled outputs fail

Josh decided (thread "Decide whether driver errors count as kills"): the driver's error is
split. `DriverError::Broken` is the driver's own failure and stays an error, never a kill.
`DriverError::Unmodelled` says the system produced an output the model's types exclude (a
node id outside the cluster, a message kind the model has no case for, a snapshot where
nothing compacts); the harness fails the replay at the input that produced it
(`Kind::Unmodelled`), so it is a kill like any failing verdict. The clean code must pass
the same inputs, as for every kill: the clean measure fails no replay.

Applies to runs made after this commit; 3b and the width experiment are not rescored. Under
the old driver, 4 mutants ended in such errors on every instance with clean raising none
(`raftrs-094`, `122`, `417`, `418`; WIDTH.md: D 253 vs 257 of 451). Report:
`research/reports/Driver errors as kills (raft-rs).md` in the project files.
