# Evidence program: the pre-registered rule (3c, v4)

**Run 3c rule (v4). Draft, not yet frozen: it freezes with a commit that says so, before any 3c
mutant runs.** 3b (v3, below) shortlisted nothing on either arm. Josh chose (Dec 7, card) to
hold the cut and rerun on targets where a family can show a kill. A review of 3b found three
things: no family could kill any of the default's 9 code survivors; all 9 wrong-model
survivors are equivalent; and the families' wins come from reaching states the walks miss
(two_phase-spec-029: the default's 140 walks never take 2 of 7 actions), or from killing
deterministically what the default kills on only some seeds. v4 keeps v3 except:

1. **Engine.** The same spock trunk as 3b (f1a3448), plus `spock walk --weight ACTION=N`
   (conformance-testbed `eval/raftrs/spock-walk-weight.patch`, 7217077), landed on the fork
   trunk before the freeze. The harness passes walk options through typed `Plan` fields,
   not environment variables. Generation fixes that land before the freeze are allowed
   (findings row 48, the tail-call blind spot). None land after.
2. **Three default arms.** Each seed runs 10 walks in every arm:
   - **D60:** uniform, up to 60 steps (3b's default).
   - **D300:** uniform, up to 300 steps.
   - **W60:** weighted, up to 60 steps. Weights come from a fixed rule applied to the
     clean model before any mutant runs. Run 100 uniform 60-step walks on the clean
     spec. An action enabled in a fraction p of visited states gets weight
     `min(12, ceil(p_max / p))`, where p_max is the largest p. The weights are frozen in
     `eval/weights/T.json`. raft-rs's hand-picked weights are not used for deciding.
   Every arm probes every input in every state, strictly. Each arm is timed alone, and
   each family's equal-time budget is computed against each arm.
3. **Counted kill (changed).** A mutant is a counted kill for group g if all of these hold:
   - its run finished;
   - some witness of g kills it (witnesses are fixed, so a kill is deterministic);
   - in every default arm, at most **k = 3** of the 10 seeds kill it within
     `10 + ceil(T_g / t_walk(arm))` walks;
   - hand triage marks it real.
   v3 counted only mutants that every seed missed.
4. **Targets: headroom first.** The candidate targets are Paxos (every model the spec
   declares, not only three_acceptors), two_phase, kvs, inbox, abp, and raft-rs. A candidate decides only if the strongest default arm, at base budget, leaves
   at least 3 viable mutants alive on 4 or more of 10 seeds. That is measured on the
   default alone, before any family witness is replayed on a mutant. Multi-Paxos and Raft
   vote stay confirmation only (Josh, Dec 6). ring, circbuf, unrelated and memref are
   expected to fail the headroom test, and they run only if they pass it. If fewer than 3
   targets pass, 3c reports "insufficient" and decides nothing. The F0006 striped store
   (conformance-testbed claude/project-thread-hbofx1, 4f8ec7a) is reported beside 3c and never
   decides. Its bugs are hand-written, and they show only in concurrent lanes. In check 2,
   keyed guard cases caught hot_mask in 21 of 100 runs at k = 4, against 0 and 5 for walks.
5. **Thresholds unchanged.** A family is shortlisted with at least 4 counted kills from at
   least 3 deciding targets, none supplying more than half. A write operator needs at least
   2 from 2. Both arms run, implementation and wrong model (v3 item 5). A group stays if it
   is shortlisted on either arm.
6. **Equal-time arm (reported, never decides).** For each family, its witnesses plus D60
   walks filling the rest of one D60 seed's time, against one D60 seed alone. This answers
   "family plus fewer walks" without changing the decision.
7. **What 3c decides.** A family not shortlisted in 3c moves to `exp/`, built in CI behind
   an experimental flag (Josh's card, Dec 7). The default's action coverage, the case and
   goal format, and anything F0007 needs stay on trunk.
8. **conditions.** By design, `--cover conditions` covers only requires with `||` or `==>`.
   A target with none gives it no witnesses. That is reported, not treated as a bug.

---

# Evidence program: the pre-registered rule (3a, amended for 3b)

**Run 3b amendment (v3), committed before any 3b run.** Run 3a ended with an empty shortlist
(eval/3a/report.md). 3b reruns the rule below, unchanged except for these points, on the
Phase 2 engine:

1. **Engine.** spock at joshvera/spock `test-generation`
   `f1a3448749788875b7e7c477cd58e43aaafb2b36`. Family witnesses come from `spock check
   --cover FAMILY --cases DIR`: each reached goal of that family is one witness (its case's
   inputs expected taken, and a last input expected refused as its probe), named
   `ACTION#GOAL_ID`. Writes are grouped by the wrong version each goal names
   (`describes.with` in the manifest, such as `writes:old value kept`); that is the
   operator. Witnesses and clean timings are frozen anew in `eval/witnesses/` and
   `eval/measure/`; 3a's are kept under `eval/3a/`.
2. **Targets.** The deciding pool is 3a's nine targets, unchanged (Josh, Dec 6: Multi-Paxos is
   not a deciding target). Multi-Paxos and Raft stay confirmation only, as in v2. raft-rs
   (the thread "Test generation against validation on raft-rs", which freezes its own mutant
   set of `src/raft.rs` before running) joins the pool as one more large target if its full
   run, through this harness, is in `eval/runs/` when the report is generated. The report
   says whether it was included. The pool threshold (at least 200 compiling mutants over at
   least 8 targets) is unchanged. *Amended 21:20 UTC, before any 3b mutant ran: an earlier
   v3 had pooled Multi-Paxos and Raft. No 3b mutant had run then.*
3. **What 3b decides.** The same thresholds decide. A family or write operator that is
   shortlisted stays on trunk. One that is not is proposed for a cut (moved to `exp/`), and
   Josh rules on it. Nothing moves before he does.
4. **Budget made visible.** The report gives each family's `T_f` per target (generation and
   replay seconds) and the extra default walks per seed that it buys.

5. **Wrong-model arm (added Dec 6 22:20 UTC, on Josh's card, before any spec mutant
   existed).** Implementation mutants ask whether a family catches wrong code. This arm asks
   whether it catches a wrong *model*: an agent's Raft model that kept `votedFor` where the
   code resets it was caught only by `--cover writes` (Spockular PR 5). Here the spec is
   mutated and the implementation is not.
   - **Targets:** the nine pooled targets plus Raft vote (raft-vote-testbed,
     `specs/raft_vote.spock`, model `three`, measured clean like the others, with
     `--threads 10`). Each target mutates one spec file: its cover model's file
     (Paxos: `specs/paxos/paxos.spock`, not the specs it refines).
   - **Spec mutants:** made by `cargo xtask eval spec-freeze TARGET`, inside the body of every
     `action` except `init`, comments skipped. The operators are:
     - `==` and `!=` swapped.
     - `<` to `<=`, `<=` to `<`, `>` to `>=`, and `>=` to `>`.
     - `&&` and `||` swapped.
     - Binary `+` and `-` swapped.
     - `true` and `false` swapped.
     - `require E` to `require !(E)`, and a require deleted.
     - One field of a `Self { ..self, ... }` update deleted, so the step keeps its old value.

     Each mutant is a diff of the spec, frozen with an id `TARGET-spec-NNN` in
     `eval/mutants/TARGET-spec.json` before any of them runs.
   - **Which mutants count:** a spec mutant that doesn't load is `unviable`. One whose
     `spock check` fails on the cover or walk model is `self-caught`: its own invariants or
     refinement catch it, and no family can be generated from it. One whose cover and walk
     models both reach the same number of distinct states with the same number of generated
     transitions as the clean spec is `same-counts`. One whose state space passes ten times the clean model's
     distinct states (at least 10,000) is `unbounded`: no family can be generated from it.
     *(Added before any spec mutant ran: deleting a ring buffer's capacity check grows the
     model without bound.)* *(Amended before any spec mutant ran: an earlier
     version dropped these as equivalent. A spot check found 20 such mutants, and several
     plainly change the transitions, such as `abp-spec-008`, whose sender skips a push that
     its resend makes anyway. Equal counts don't prove an equal graph. So `same-counts`
     mutants run like wrong models. A truly equivalent one can't be killed, and with no
     denominators in the rule it changes no count. The report lists them apart.)* Unviable, self-caught and unbounded mutants are reported and never count. The rest are
     non-equivalent wrong models.
   - **Runs:** for each spec mutant, every family is generated from the wrong model (`spock
     check --cover F --cases`, as in measure) and replayed strictly against the unmodified
     implementation, judged by the wrong model. The default walks the wrong model with the
     same seeds and probes every input in every state, judged by the wrong model. A failing
     replay or a panic kills. Budget charging, base budget, timeouts and triage are as for
     implementation mutants, and use the clean measures (the wrong model's generation time is
     not charged again).
   - **Decision:** the same thresholds, applied to this arm on its own. The arm is sufficient
     with at least 100 spec mutants run over at least 5 targets. A family or write
     operator stays if it is shortlisted on either arm. Otherwise a cut is proposed.
   - **Seeded wrong models:** the Spockular Raft model that keeps the vote (its closest
     one-line form in `raft_vote.spock`, `vote` left out of `replicate`'s update) turned out
     to be the same change as `raft-spec-072`, which the mutator made by itself. It counts as
     that machine spec mutant, and the report names it; there is no separate seeded set.
   - **Frozen sets:** 149 wrong models plus 20 same-counts mutants over 10 targets; the wrong models are (ring 7, circbuf 3, unrelated 9,
     memref 17, abp 20, two-phase commit 9, Paxos 11, inbox 15, KV store 16, Raft vote 42),
     in `eval/mutants/*-spec.json`. Before they were committed, one spec mutant
     (`ring-spec-006`) was run once as a harness smoke test, and its output was deleted.

Disclosure for v3: this amendment was written after all of 3a's results were known. The
case-file engine and raft-rs were chosen by the plan owner, not from kill data. Before this file was committed, the
harness was smoke-measured on the clean Paxos and Multi-Paxos implementations with spock
f1a3448 (no mutants).

---

# Run 3a rule (v2), as committed before 3a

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
