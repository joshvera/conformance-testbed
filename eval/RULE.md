# Evidence program: the pre-registered rule (3c, v4)

**Run 3c rule (v4). Frozen** on Dec 7, 2026, by the commit that adds this paragraph, before
any 3c mutant run. At the freeze: the 3c report code is `eval/report3c.py` at that commit (run
stage by stage by `eval/run3c.sh`, with `eval/corpus3c.py` and `eval/lint3c.py`); S60's draws
are conformance-testbed 931f409 and raft-vote-testbed ac819ba; the harnesses are this
repository at that commit and raft-vote-testbed ad24383bd4b60517be491de555bbfba3b41224a3;
spock is joshvera/spock 19890ceda9ae48f0fdca8c0363c7505ca36a1db3 (test-generation plus PR
77). The twelve reach tables and W60 weights are 72dee8a's, made with spock a843444; from
a843444 to 19890ce only `spock trace` (sessions) and a clippy allowance change, so `spock walk`
and `spock check` answer the same. The measures (item 4), corpora R and replay times (item 14)
are made at the freeze commit by `eval/run3c.sh measure` and committed before stage 1. Fable
reviewed this text in 11 rounds, scoring 3, 3, 4, 4, 4, 4, 4, 4, 4, 4 and 5 out of 5.
**Refrozen** by the commit that adds this sentence: the first freeze (84b90a3) failed its own
measure stage on Paxos's second pair, whose eval test started the implementation from
`three_acceptors` and probed acceptors and values `one_acceptor_walk` lacks. Only
`crates/drivers/paxos/tests/eval.rs` changed; no mutant had run and no measure was kept.
C's labels (`eval/lint/labels.json`) were made between the two freezes, as item 16 allows.
Where v4 says nothing, v3 (below) applies.

**Disclosure.** v4 was written after 3b's results (nothing shortlisted) and raft-rs's (no
counted kills) were known, and after a review of 3b found three things. No family could kill
any of the default's 9 code survivors. The 9 wrong-model survivors are equivalent. And the
families' wins came from reaching states that walks miss (two_phase-spec-029: the default's
140 walks never take 2 of 7 actions), or from killing every time what the default kills on
only some seeds. Josh chose (Dec 7, card) to hold the cut and rerun 3c on targets where
covers and walks can be compared as two ways of searching the spec.

**The questions.** Covers aim at goals, and walks sample behaviors. Each reaches states the
other misses. 3c asks four separate questions, on sequential targets only (concurrent lanes
are out of scope, item 10):
- **Kills (items 5 to 8), decides families:** at equal cost, does the family catch bugs that
  the strongest walks miss, often enough to be worth keeping?
- **B, detection delay (item 14), decides families:** over 20 CI runs after a bug lands, do
  the family's witnesses find it sooner than walks plus saved walks that cover the same
  goals?
- **A, the default walk (item 13), decides only Spock's default walk scheme.**
- **C, unreachable goals (item 16), decides only whether they become a lint.**

**Reframing (Dec 7).** Items 12 to 16 come from section 5 (revision 3) of the report "Steering
walks toward spec goals" (/mnt/project-files/research/reports/). Josh adopted it on a card on
Dec 7 at 02:34 UTC, choosing the option with the S60 swarm arm: a family stays if it kills
**or** detects sooner (item 15); unreachable goals move to the lint question C; S60 decides
only the default walk. The reframing was written after 3b's results and the v4 reach table
were known.

1. **Engine.** spock test-generation, which now has `spock walk --weight` (joshvera/spock PR
   75) and `spock trace --session` (PR 76: one checker process per thread, the same verdicts
   10 to 100 times faster), plus `spock check --cover F --walk-seed S --walk-steps N
   --walk-weight A=N` (PR 77: the goals one walk reaches; its commit a843444 also reports a
   walk's short-circuit guard hits), at the commit named in the freeze. The harness passes walk options as typed `Plan`
   fields. Generation fixes that land before the freeze are allowed, such as findings row 48
   (the tail-call blind spot). None land after.

2. **Targets.** Josh ruled (card, Dec 7) that Multi-Paxos and Raft vote decide. The
   candidates are Paxos, two_phase, kvs, inbox, abp, Multi-Paxos and Raft vote, plus ring,
   circbuf, unrelated and memref. **Reach gate:** a candidate decides only if, in the frozen
   reach table (item 4), the strongest arm reaches some family goal in fewer than 30 of its
   100 clean walks. Otherwise walks already reach everything the covers aim at, and the
   target can't separate them. Concretely, with the arms' schemes of item 4 (uniform for
   D60 and D300, W60's chosen scheme), the **goal universe** of a target is every action and
   every guards, writes and conditions goal that at least one of the five schemes' (uniform,
   inverse, iterated, goal path, D300) 100 calibration walks reaches. An arm's **score** is
   (the minimum over the universe of the number of its 100 walks that reach the goal, then
   the sum). The **strongest arm** is the one of D60, D300 and W60 with the largest score
   (minimum first, then sum, then the order D60, D300, W60). A target passes the gate when
   the strongest arm's minimum is under 30. Goals no calibration walk reaches are outside the
   universe; item 12 counts them. In the reach tables committed with this text, four targets
   pass: Paxos, two_phase, Raft vote and Multi-Paxos; these are the **deciding targets**.
   The freeze commit's tables decide: if they differ from the lists and counts in items 2,
   12, 13 and 17, those are rewritten before the freeze.
   If fewer than 3 targets qualify, 3c does not run until
   targets are added. raft-rs is out of scope for 3c: it is not a
   candidate and has no reach table. All of a spec's models are one
   target. Paxos runs on `three_acceptors`/`three_ballots` and on `one_acceptor_walk`, and a
   mutant killed under either counts once, for Paxos. Gate, W60 scheme, strongest arm, T,
   t_walk, R and fills are per model pair (`eval/reach/paxos.json`, `paxos1.json`). Paxos
   passes the gate if either pair does. In A and B, a Paxos run on seed s is both pairs'
   runs on seed s, and it kills if either kills; its time is the sum. A goal is rare on
   Paxos if it is rare on either pair, counted once by description. Multi-Paxos runs a random sample of 30
   implementation mutants (the viable ids of `eval/mutants/multipaxos.json` plus the
   viable `multipaxos-del` ids) and 30 spec mutants (the ids `cargo xtask eval spec-freeze
   multipaxos` classes wrong model or same-counts, frozen before the sample): in each pool
   the ids sorted by SplitMix64's finalizer (as `eval/sample3c.py` computes it) of the 64-bit FNV-1a
   hash (over UTF-8 bytes) of "3c:" plus the id, the first 30 taken (a pool under 30 is taken whole). It is frozen in `eval/mutants/multipaxos-3c.json`. Its D300 arm is skipped
   if one clean walk takes over 60 s.

3. **Mutants.** Both of v3's arms run, and their counted kills are pooled (a target counts
   once; item 8). v4's sufficiency test (item 5) replaces v3's pool thresholds on both arms:
   - cargo-mutants' mutants (the implementation arm);
   - spec mutants (the wrong-model arm).
   One operator is added before any run: **assignment deletion**, frozen by
   `cargo xtask eval del-freeze T` into `eval/mutants/T-del.json`, with ids `T-del-NNN`. In
   the target's implementation file, outside `#[cfg(test)]` and `fn main`, it deletes one
   statement per mutant. Each statement is one of these:
   - an assignment or compound assignment to a place: `x = e;`, `self.f = e;`, `v[i] = e;`,
     `*x = e;`, and any compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`,
     `<<=`, `>>=`);
   - a call statement to exactly these methods, on a mutably borrowed receiver: `x.push(e);`,
     `x.insert(..);`, `x.remove(..);`, `x.clear();`, `x.extend(..);`, `x.retain(..);`,
     `x.truncate(..);`, `x.pop();` used as a statement.
   `let` bindings are not deleted. A mutant that doesn't compile is unviable. cargo-mutants
   never deletes an assignment, and that is the fault class writes targets. The operator
   was added after 3b, so every count is reported with and without deletion mutants, and a
   family kept only through them is labelled so.

4. **Default arms.** Each arm gets the same wall time per seed: T = 10 × t_walk(D60), and
   arm a walks max(1, floor(T / t_walk(a))) times per seed, with t_walk(a) the median of the
   200 per-walk wall times of arm a on the clean implementation over run seeds 1000 to 1019
   (10 walks each), regenerated for every deciding target at the freeze commit. The freeze
   commit changes `cargo xtask eval measure` (seeds) and `Budget` (median, not mean) to match,
   and removes `cargo xtask eval weights`, whose inverse-only output `eval/reach.py` replaces (`cargo xtask eval
   measure --arm a`, frozen in `eval/measure/`; D60 walks 10). Every arm is strict and probes every
   input in every state.
   - **D60:** uniform walks of up to 60 steps (3b's default).
   - **D300:** uniform walks of up to 300 steps.
   - **W60:** weighted walks of up to 60 steps.
   W60's weights are derived once from the clean spec, using seeds 1000 to 1099, which no eval
   walk uses (eval run seed s walks seeds s × 1,000,000 + k; the harness caps a seed's walks at 999 and
   reports any cap it applied):
   1. Run 100 uniform 60-step walks.
   2. An action taken in a fraction p of all steps weighs `min(12, ceil(p_max / p))`.
   3. An action never taken weighs 12.
   Two more schemes are derived with the same seeds, and uniform counts as a fourth:
   - **iterated:** the same formula applied 3 times, each round measuring p on the previous
     round's weighted walks;
   - **goal path:** weight 12 on every action of every `--cover actions` case (on the
     pair's cover model: `three_acceptors` for `paxos`, `one_acceptor_walk` for `paxos1`) that reaches an
     action that uniform walks take in fewer than 10 of the 100 walks, and 1 on the others.
   Per target, W60 uses the scheme with the largest minimum, over item 2's goal universe, of the number of its 100 clean walks (seeds 1000 to 1099) that reach the
   goal. Ties go to the larger sum, then to the first in the order uniform, inverse, iterated, goal path. If uniform wins, W60 is
   reported identical to D60. A walk reaches a goal when `spock check --cover F --walk-seed S`
   (item 1) reports it reached: the walk's states satisfy the goal, and its witness is the
   walk's prefix plus the goal's step. A conditions goal is one row of its require's table.
   For a guards goal, the report's `form` must also
   equal the form of that goal in the same model's own search (`spock check --cover guards`
   on the walk model, or on the wrong model for its walks): a walk's `short_circuit` hit
   counts only where that search reports the goal as `short_circuit`; elsewhere it is not a
   reach. Items 2, 12 and 14 (R) and the reach and luck labels all use this definition.
   `eval/reach.py` computes this for clean models, writes every scheme, the scores and the choice into
   `eval/reach/T.json`, and writes the chosen weights to `eval/weights/T.json` (empty when
   uniform wins), which `cargo xtask eval run --arm w60` reads (Raft vote's harness in raft-vote-testbed
   reads `eval/weights/raft.json` from this repository at the freeze commit). All twelve tables are
   generated at one commit, named in the freeze. For spec mutants, the reach and luck labels
   come from 100 walks of the wrong model.
   An arm whose 100 clean walks are step-for-step identical to D60's is reported as
   identical and does not count as a separate arm. Before any mutant runs, a **reach table**
   is frozen: for each target, how many of the 100 clean walks in each arm take each action,
   and how many of each family's goals each arm's walks reach. Each counted kill is
   labelled:
   - **reach:** no arm's clean walks reach any killing witness's goal;
   - **luck:** some arm's walks reach a killing witness's goal but miss the mutant.
   Actions' counted kills are also reported against D60 and D300 alone, because the
   goal-path scheme steers walks with `--cover actions` output.
   - **S60, swarm (an A arm only, item 13):** each walk draws, from its own walk seed, an
     inclusion mask (each action in with probability 1/2, redrawn until not empty), a weight
     per included action, log-uniform on [1, 16] and rounded to a whole number, and a length
     uniform on [30, 300]. Excluded actions get weight 0, which `spock walk` picks only when
     no included action has a move. The harness draws these with SplitMix64 seeded by the
     walk seed and passes them as `--weight` and `--steps`. Draw order: actions in the
     spec's declaration order; per action one draw u for the mask (in if u < 1/2), then, for
     included actions, one draw v giving weight round(16^v) (v in [0, 1), so 1 to 16); then
     one draw for the length, 30 + floor(271 × w). A draw is the top 53 bits of the next
     SplitMix64 output over 2^53. If the mask is empty, the draws repeat from that point. S60
     has no tuned parameters. The freeze names the commit of the S60 code.
   Every arm runs on every viable mutant, at its base budget (no family replayed). A needs
   that: a weighted arm can lose a mutant uniform walks kill easily (on two_phase, W60 takes
   `rm_choose_to_abort` in 25 of 100 walks against uniform's 86).

5. **Contested mutants (replaces v3's pool threshold and v4-draft's headroom gate).** First,
   every viable mutant runs every default arm at its base budget, with no family replayed.
   A mutant is **contested** if no arm kills it on all 10 seeds. Here and in items 6, 8 and
   14, "arm" means D60, D300 and W60 only. S60 never enters the contested or counted-kill
   definitions, so adding it does not raise the families' bar. The one exception is triage:
   an S60 kill of a mutant triaged equivalent corrects that triage (below), and the mutant
   is then real everywhere.
   - **Killed on some seed:** a contested mutant that any arm kills on any seed is real,
     with no hand triage.
   - **Killed on no seed:** these are triaged by hand before any family is replayed on
     them. A mutant is **equivalent** when no behaviour a user can observe differs, shown by
     an argument or a bounded check. It is **not_behavioural** when a failure would come
     from the harness or driver, not the mutated behaviour. Otherwise it is **real**.
   - **Triage errors:** a family kill or an S60 kill of a mutant triaged equivalent is
     listed as a triage error, and the mutant counts as real.
   A real contested mutant is **eligible** when every arm kills it on at most 3 of 10 seeds,
   or when it passes the item 6 rerun at the base budget. 3c is sufficient if there are at
   least 8 eligible mutants, twice the shortlist bar, over at least 3 deciding targets, with
   no target supplying more than half and both arms pooled. Otherwise it reports
   "insufficient" for the kill question, for every family; item 15 says what follows.

6. **Counted kill (replaces v3's).** A real contested mutant is a counted kill for group g
   when some witness of g kills it, and every default arm misses it often enough. The bar,
   within that arm's budget plus g's extra walks (`ceil(T_g / t_walk(arm))`):
   - every arm kills it on 0 of 10 seeds; or
   - an arm killed it on 1 to 9 seeds: rerun it on seeds 10 to 39 in every arm (Multi-Paxos:
     seeds 10 to 19, and a 20-seed bar of 6), each seed
     walking its base budget plus g's extra walks. It counts if no arm kills it on more
     than 12 of the 40 seeds (30%).
   Why 30%: such a mutant survives a single default seed 70% of the time or more, which a
   family's fixed witness never does. With 40 seeds, a true kill rate of 20% counts 96% of
   the time, 30% counts 58%, and 40% counts 13%.
   The report also gives, per group, the sum over its killed mutants of
   (1 - the strongest arm's kill rate). That is how much luck the group removes.

7. **Cost.** Generating one family on one target is capped at 30 minutes and 8 GB of memory.
   A family that
   doesn't generate within the cap is recorded as "did not generate" for that target. It is
   reported per family and target, and its count there is 0. Each family's time (generation
   plus replay) buys every arm extra walks, as in v3.

8. **Shortlist (v3's thresholds over both arms pooled).** A family needs at least 4 counted
   kills from at least 3 deciding targets, with no target supplying more than half. A write
   operator needs at least 2 from 2. The kills are counted over both arms together, and a
   target counts once. A family that meets these thresholds is shortlisted even when the
   kill question is otherwise insufficient (item 5).
   - **Assessable:** a family (or write operator) is assessable when at least 4 eligible
     mutants (2 for an operator) lie on at least 3 deciding targets (2 for an operator) where
     it yields witnesses. A target where it did not generate counts as one with witnesses.
     One that isn't assessable is reported "unassessed", with the targets that would assess
     it, and item 15's table decides. Conditions is the expected case.
   - **Redundancy:** among the four families only, the report lists each shortlisted
     family's counted kills that no other shortlisted family makes. If there are none, it
     says "kept, redundant with X". That never cuts a family by itself; Josh rules on it.

9. **Per-arm counts and the equal-time arm (reported, never decide).** Counted kills are also
   given against each arm alone. For each family: its witnesses plus D60 walks
   filling the rest of one D60 seed's time, against one D60 seed alone.

10. **Reported beside 3c, never deciding:**
    - the striped store from F0006 (claude/project-thread-hbofx1, 4f8ec7a: hand-written bugs
      seen only in concurrent lanes; keyed guard cases caught hot_mask in 21 of 100 runs at
      k = 4, against 0 and 5 for walks);
    - hand-seeded mutants;
    - `--cover conditions` covers only requires with `||` or `==>`, so a target without
      them gives it no witnesses. That is reported per target.

11. **What 3c decides.** Josh chose on Dec 7 that whatever fails 3c moves. A family moves to
    `exp/` (built in CI behind an experimental flag) only as item 15's table says. The
    default's action coverage, the case and goal format, and anything F0007 needs stay on
    trunk.

12. **Pre-freeze checks (run before the freeze; results committed with it).**
    - **Rare witness goals.** For each family and deciding target, `eval/witness_reach.py`
      counts the family's witness goals (goals its `--cases` search reaches on the cover
      model; for actions, every action the search reaches) that the strongest arm's 100 calibration walks reach
      in fewer than 30 walks (**rare**), and in none (**zero-reach**). Goals are matched
      across models by their description, not their id, because ids hash the model's name;
      a goal with no match on the walk model is listed apart and not counted. Result at the
      freeze's reach commit (`eval/reach/witness_reach.txt`): rare (zero-reach)
      goals per target, Paxos's two model pairs together:
      - actions: two_phase 1 (0); none elsewhere.
      - guards: Multi-Paxos 5 (1); none elsewhere.
      - writes: Paxos 6 (0), Raft vote 7 (0), Multi-Paxos 41 (1); two_phase none.
      - conditions: Paxos 2 (0), Raft vote 5 (2), Multi-Paxos 2 (0); two_phase has no
        conditions goals.
      So B is insufficient in advance for actions and guards (rare goals on one target
      each), and assessable for writes and conditions if they have enough contested mutants.
    - **Every arm on every viable mutant** (item 4) is not a pre-freeze check: it is the
      first stage after the freeze (`eval/run3c.sh base`), once the freeze's measures exist.

13. **A: which walk scheme becomes Spock's default (decides the default, not families).**
    - Arms: D60, D300, W60 and S60 (item 4), on the deciding targets (Paxos, two_phase, Raft
      vote, Multi-Paxos) only. A mutant is **A-contested** when (some arm of the four kills
      it on some seed of 0 to 9, or it is triaged real (item 5)) and at least one of the four
      arms misses it on at least one of seeds 0 to 9. So a mutant D60 kills every time but a
      challenger sometimes misses enters A. Only A-contested mutants enter A.
    - **Runs:** every A-contested mutant runs every arm on seeds 10 to 49 (Multi-Paxos 10 to
      29), held out from the seeds that selected it; each seed is one run at item 4's equal
      time T. p and d are as in item 14 (walks only, smoothed).
    - Nothing about an arm is tuned on eval seeds: W60's weights come from seeds 1000 to
      1099, and S60 has no tuned parameters.
    - Metric: mean detection delay (item 14, N = 20) per A-contested mutant, per target;
      "pooled" means the mean of the per-target means over targets with at least 5 A-contested
      mutants, weighted equally.
    - **Decision:** a challenger replaces D60 only if it is non-inferior on every target with
      at least 5 A-contested mutants (90% interval of the mean delay difference, challenger
      minus D60, whose upper end is below +0.5 runs per mutant) and better pooled by at least 1 run per
      A-contested mutant. If several challengers qualify, the one with the lowest pooled
      mean delay wins.
    - **Insufficient:** fewer than 2 targets with at least 5 A-contested mutants. D60 stays.
    - Known before the freeze: on every gated target, every calibration walk stops with no
      moves left within 25 steps, so D300 equals D60 and S60's length draw has no effect
      there; Multi-Paxos's W60 is uniform. A compares few distinct arms on deciding targets
      and leans toward D60 by design.

14. **B: do witnesses detect bugs sooner than walks plus saved walks (decides families).**
    Horizon: N CI runs after a bug lands, each on a fresh seed; seed s stands for one run.
    N = 20 decides. N = 5 and N = 100 are reported from the same runs (only d changes; cost
    is charged at N = 20).
    - **Family goals** on a target are the family's witness goals there (item 12), matched
      to walk goals by description. A target where the family yields no witnesses is left
      out of its statistic; a target where it did not generate has delta 0. A target with no
      real contested mutants is left out of every family's statistic, its control choice, the
      noise floor and the bootstrap (it draws nothing), and cannot be one of the 2 targets
      showing delta > 0.
    - **Configurations**, each with per-run time T (item 4); every fill is
      max(0, floor((T − replay time − cost/20) / t_walk(W\*))) walks of W\*, and a fill
      floored at 0 is reported as an overrun:
      - **W\*:** the strongest arm alone (cost 0, no replay).
      - **W\*+R:** a saved corpus R replayed, then the fill. R is built from one 20-seed slice
        of W\*'s calibration walks (1000-1019, ..., 1080-1099; five R's): repeat, while some
        family goal not yet in R is reached by a walk of the slice, take that goal reached by
        the fewest walks of the slice (ties: lowest goal id), add the whole lowest-seed walk
        of the slice that reaches it; stop when the next walk would push R's replay time
        past T/2. Cost: 20 × t_walk(W\*). On the wrong-model arm, R is rebuilt from each
        wrong model's own calibration walks. There, the family goals are the witness goals of
        the family generated from that wrong model (v3), and R's walks are 100 walks of that wrong
        model on walk seeds 1000 to 1099, with W\*'s step limit and the clean spec's frozen
        weights (`eval/weights/T.json`, not re-derived), sliced as above. A wrong model's R is not measured: its replay time
        is its number of walks × t_walk(W\*), and its F uses the clean F's measured replay
        time (v3). No wrong-model replay runs before the freeze.
      - **W\*+F:** the family's witnesses replayed, then the fill. Cost: generation time.
      Replay time: each clean F and each clean R is replayed 5 times on the clean implementation at the
      freeze commit (`eval/measure/`), and its replay time is the median total. While R is
      being built, a walk's replay time is t_walk(W\*). If W\*+F's replay time plus cost/20
      exceeds T on a target, the family's delta there is 0.
    - **Runs:** every real contested mutant (item 5) on a deciding target runs D60, D300 and
      W60 (each alone at T), the five W\*+R and W\*+F on seeds 10 to 49 (Multi-Paxos 10 to 29). Replay kills and walk kills
      are recorded apart. A replay is deterministic, so each R and F is replayed once per
      mutant. A fill's walks are W\*'s first walks of that seed (walk seeds s × 1,000,000 + k,
      the same weights and steps), so they are read from W\*'s own run on the seed, which
      records the index of its first killing walk, instead of being walked again. On Paxos
      the fill and the overrun test are per model pair, and an overrun on either pair gives
      the family delta 0. A wrong model's W\*+F is charged the clean F's generation time.
    - **Per-run probability.** Walks: p_walks = (k + 0.5) / (n + 1), k of n seeds killing.
      Replays are deterministic, so they are **not smoothed**: p_R and p_F are the fraction
      of the n runs whose replay kills. W\*+R: p = 1 − (1 − p_R)(1 − p_walks) per R, and
      d (below) is computed per R and then averaged over the five R's; W\*+F likewise with
      p_F; W\*: p_walks.
    - **Detection delay** d_c(m) = sum over k = 0 to N − 1 of (1 − p_c(m))^k (N terms).
    - **Statistic.** For each target, the control is whichever of D60, D300, W60 (each alone)
      and W\*+R has the lowest mean delay (ties: the order D60, D300, W60, W\*+R) over the target's real contested mutants. delta_F(m) = d_control(m) −
      d_{W\*+F}(m), except that a mutant with p_F(m) = 0 contributes min(0, delta_F(m)):
      witnesses that never kill can't win B through the time they leave to walks.
      delta_F = the mean over targets of the per-target mean, both mutant arms pooled. A
      family with p_F = 0 on every mutant fails B.
    - **Bar:** max(1 run, twice the noise floor). The noise floor is the 95th percentile (nearest rank: the
      190th of 200, ascending) of
      |delta| between the control on one half of the seeds and on the other, aggregated
      exactly as delta_F (per family, its own control and targets), over 200 random
      half-splits, computed on 3c's data. A family passes B if delta_F meets the bar,
      the 90% interval excludes 0, and at least 2 targets show delta > 0 with none
      supplying more than 75% of the positive sum.
    - **Sufficiency (per family):** B is assessable for a family when it has rare witness
      goals (item 12) on at least 2 deciding targets and at least 8 real contested mutants
      on deciding targets where it yields witnesses. Otherwise B is **insufficient**. Sufficiency is
      tested first: an insufficient B is neither pass nor fail, whatever p_F is. A target where
      the family did not generate does not count toward sufficiency.
    - **Intervals** (items 13 and 14) are two-level percentile bootstraps, 2,000 replicates:
      per replicate, resample mutants within each target, then seeds within each mutant,
      the same seed indexes for every configuration (paired). Each comparison has its own SplitMix64
      stream, seeded with the 64-bit FNV-1a hash (over UTF-8 bytes) of "3c:A:" plus the
      challenger's arm name, or "3c:B:" plus the family name. It draws targets in the order
      Paxos, two_phase, Raft vote, Multi-Paxos, mutants in byte order of id; an index is floor(u × size)
      for a draw u (item 4); per target, all mutant draws come first, then each
      drawn mutant's n seed draws in draw order; targets left out of a statistic draw
      nothing. "90% interval"
      is the 5th to 95th percentile of the 2,000 replicates (nearest rank, no interpolation).
      The control (above) is re-chosen in each replicate, and in each half-split separately
      on each half, by the lowest mean delay on that half. The half-splits draw from the same
      stream afterwards: per split, one shuffle per target in target order, each a
      Fisher-Yates shuffle (i from the last index down to 1, swap with floor(u × (i + 1))) of
      that target's seed indexes, first half against second.

15. **Verdict for families.** Per family, from the kill question (item 8: shortlisted, not
    shortlisted while assessable, or unassessed/insufficient) and B (item 14: pass, fail, or
    insufficient):

    | Kills \ B           | pass  | fail                     | insufficient             |
    |---------------------|-------|--------------------------|--------------------------|
    | shortlisted         | stays | stays                    | stays                    |
    | not shortlisted     | stays | moves                    | moves                    |
    | unassessed/insuff.  | stays | moves                    | stays, marked unproven   |

    The last cell is Josh's ruling of Dec 7 (card), applied per family. The cell
    "unassessed × fail: moves" is Josh's ruling of Dec 7, 03:05 UTC (card), before the freeze. Two correlated
    chances per family over four families: the report states this multiplicity.
    Determinism and minimality are reported, never deciding. Row 2 applies only when item 5
    is sufficient and the family is assessable. If item 5 is insufficient, every family
    not shortlisted is in row 3. Write operators are judged on kills only: one shortlisted
    stays; one not shortlisted moves (item 11) when item 5 is sufficient and the operator is
    assessable; otherwise it stays, marked unproven.

16. **C: should unreachable goals become a lint (decides the lint, not families).**
    - C is decided on clean specs only. On the clean spec of every candidate target (item 2),
      list the goals `spock check --cover actions,guards,writes,conditions` reports
      unreachable on every model the target uses (a goal reached on one model is not listed);
      a goal counts once per target, matched by
      description (item 12). Goals a viable wrong model makes unreachable (reachable on the
      clean spec) are reported apart and never decide.
    - Triage: three raters, each a fresh claude-fable-5-2 agent given the prompt in
      `eval/lint-rubric.md`, label each goal; the majority label counts (no majority:
      "intended"). Labels are committed to `eval/lint/labels.json` on the first run and are
      final.
    - Needs at least 10 unreachable goals over at least 3 targets, else "insufficient".
    - If more than half are dead code or too narrow (a tie is not), unreachable goals become
      a default-on warning of `spock check` (the F0008 lint RFD), whatever happens to the
      families.

17. **Disclosure for items 12 to 16.** They were written after 3b's results, the reach
    tables and item 12's counts were known, and after several Fable reviews of this text; the
    freeze commit states their number and scores. Round 4 reversed the rater prompt's tie order to favour
    "intended", after the unreachable counts below were known.
    - Section 5 of the steering report required zero-reach goals (no calibration walk
      reaches them) on 2 targets for B to be assessable. Under that test B would be
      insufficient for all four families (zero-reach goals: guards and writes on Multi-Paxos
      only, conditions on Raft vote only, actions none). The rare-goal test (under 30 of
      100) was chosen after seeing this, and it makes writes and conditions assessable.
    - Every calibration walk on the gated targets stops with no moves within 25 steps.
    - The Multi-Paxos sample first sorted by FNV-1a alone, which orders ids by their shared
      prefix and put no deletion mutant in the sample; the finalizer was added after seeing
      that ordering, before any mutant ran.
    - Until a843444, walks never credited short-circuit guard goals, which made 6 of
      Multi-Paxos's guards goals look never walked (item 12 had 11 rare, 7 zero-reach; now
      5 and 1). The deep eval targets thread found it. Gate and W60 choices did not change.
    - two_phase's gate minimum, 25, is a goal W60's own goal-path weights made rare:
      `rm_choose_to_abort` (uniform walks take it in 86 of 100, W60 in 25). It is item 12's
      one rare actions goal. B's control includes D60 alone, so this doesn't weaken B.
    - The clean specs' unreachable goals (item 16) could be counted before the freeze:
      Paxos 3, 2 and 9 on its three models (2 on every model, which is what item 16 lists),
      two_phase 4, Multi-Paxos 15, Raft vote 6, and
      18 more (all writes) on the other seven candidates: kvs 2, inbox 3, abp 6, ring 2,
      circbuf 2, unrelated 2, memref 1; 45 in all under item 16's listing, 35 or more of them
      writes goals. C's "10 over 3 targets" bar is known to be met.
    - C is decided on clean specs only, a change from section 5 (which also counted wrong
      models' goals) made after review: a goal a planted bug makes unreachable can't be
      "intended", so wrong models would vote for the lint by construction.
    - Section 5 (revision 3) of the steering report was not re-reviewed; this text was.
    - Written after round 11 while building the code, and not re-reviewed: each R and F is
      replayed once per mutant, and a fill's walks are read from W\*'s own runs (item 14);
      on Paxos an overrun on either model pair gives delta 0; a wrong model's W\*+F is
      charged the clean F's generation time; stage 1 (every arm on every viable mutant)
      runs after the freeze, not before it (item 12). `eval/lint3c.py` lists 45 unreachable
      goals over 11 targets on the clean specs, the count above.


18. **Addendum: new deep targets for B, for actions, guards and writes (written Dec 7, after 3c ran).**
    Josh chose this on cards (Dec 7, 14:19 and 14:41 UTC) and in a message (14:43 UTC, two
    rare-writes targets "for an addendum"). 3c's B was insufficient for actions and guards
    (rare witness goals on one deciding target each, item 12), and writes failed B (p_F = 0
    on every mutant: its only kills, on Multi-Paxos, came from a fill that overran T). New targets may supply evidence for these three families ("a family"
    below). Words as in items 1 to 17; "arm" means D60, D300 and W60, as in item 5.
    - **What stays final.** Conditions moves; the write operators stay unproven; A (W60) and
      C (lint) stand. The three families' kill row in item 15 stays row 3 (kills unassessed)
      whatever new targets show. Counted kills are not computed on new targets.
    - **One freeze.** There is one addendum freeze, committed by Dec 21, 2026, 23:59 UTC,
      and every admissible spec enters it. If none is committed by then, each family takes
      its 3c verdict: actions and guards stay marked unproven, writes moves. Until then
      writes' move waits. Josh chose (card, 14:41 UTC) to wait for a second rare-guards
      target; placement is it (Candidates). The freeze descends from 606e4aa; "committed
      before" is judged by git ancestry; a deadline is met by a commit pushed to origin by
      then.
    - **Candidates.** `eval/targets/candidates.md` (targets thread's branch, ba0dac1 and
      later) lists every spec measured for deep targets (reach, generation or kills), each
      revision with its reach, and every implementation attempt, with date and commit. From
      ba0dac1 on, a new spec or committed revision is listed before it is measured;
      uncommitted revisions are described. The list is closed at 606e4aa (targets branch): admit deep and the second rare-guards
      spec, placement, are its last entries. At this item's writing it lists lsm, locks (small, deep), admit, ebr, buddy,
      hints, sweep, defrag and ckpt. Revisions of one spec are one spec, and only the
      revision committed when its implementing agent starts is admissible; the log records
      that commit, the spec's and API's blob hashes, the model, and the agent's start and end
      times, and names the spec's cover and walk models before the agent starts (admit:
      deep), and before the admission tools run on it; for the four agents that started at
      ba0dac1, the models listed in ba0dac1's `candidates.md`. Its reach numbers come from the targets branch's tools and its "rare" is not
      item 12's; admission recomputes both at spock 19890ce with `eval/reach.py` and
      `eval/witness_reach.py`. The report
      lists every candidate, admitted or not, and why.
    - **Target.** One spec is one target (item 2), with exactly one implementation under this
      item. If a spec has several models, its cover and walk models are named in the log
      before its agent starts and form one model pair, as in item 2; the gate and rare goals
      are judged on that pair only. Specs without an agent are judged on: lsm small, locks
      deep, ebr deep, buddy small. Specs sharing an action's text with hints are one
      design: a spec shares text when any action body (the text between an `action`'s braces,
      `//` comments to end of line removed, every whitespace run collapsed to one space, ends stripped; `init`
      included) is byte-identical to an action body of hints or of a spec already sharing text with it
      (transitive) (checked by `check18.py`). Hints
      counts for nothing (Admission); of the rest only the first in `candidates.md` (sweep)
      counts toward any 2-target test; any later one is treated like hints (with-hints set
      only). The list is closed (Candidates), so no
      spec returns under another name.
    - **Implementation.** Every listed spec that passes item 2's gate with a rare witness
      goal (item 12) of actions, guards or writes, both decided by the admission tools above run on every
      listed spec before the freeze, gets one implementing agent before the freeze; lsm and locks are never admitted (their earlier implementations ran
      against mutants). One agent per spec, model claude-opus-5-5,
      given exactly `specs/PROMPT.md` as committed at ba0dac1 (paths substituted), the spec,
      and an API description holding signatures, the state mapping and, where the spec has
      several `require`s in one action, the refusal order (the driver observes which
      refused, in the spec's order); all are committed
      before the agent runs. The targets thread writes the driver from the spec and API, using
      only the API's signatures; for specs whose agent has not yet started, it is committed
      before the agent runs (the hints_v3, sweep, defrag and ckpt drivers came after their
      implementations, Disclosure). At most 2 driver fixes
      per spec after its agent ends (driver commits before the agent don't count), each
      after a clean-measure false alarm (here, the targets thread's D60 100-walk measure
      logged in `candidates.md`, which also triggers repairs) and logged in `candidates.md` with
      the trace and diff; they use no repair, and are made only when the trace shows the driver contradicting
      the spec or API, with that reason logged; any other false alarm uses a repair. No
      driver changes after the freeze. Repairs:
      at most 3, by the same agent, each given only the failing clean-measure trace.
      "Failed" means only that an agent ran and its implementation, when the agent ends,
      does not compile or still raises a false alarm after its repairs, or the driver needed
      a third fix. An agent that cannot be resumed for a repair is replaced by a fresh
      claude-opus-5-5 agent given the original inputs, the code and the trace, and that
      uses a repair; a failed spec is listed,
      not admitted and not retried. For hints_v3, sweep, defrag and ckpt, whose agents may have
      started before ba0dac1 was committed: each is admissible only if the spec, API and
      prompt text its agent was given equal ba0dac1's blobs (`API_v3.md` for hints_v3). For
      every agent, the record is `eval/targets/agents/<module>/prompt.txt`, the prompt
      string passed to the agent tool, copied from the session's tool-call record, with the
      tool's reported duration; the spec and API it read from disk are those at its start
      commit, which `check18.py` checks are unchanged in git from that commit to the
      implementation commit. `check18.py` transforms ba0dac1's prompt blob (b56865f8) exactly so,
      and compares bytes: drop the heading line and the blank line after it; join the body
      lines with single spaces; prefix `Working directory: /home/claude/conformance-testbed. `;
      end with one newline; substitute NAME, MODULE and API_FILE by this table (NAME, MODULE,
      API_FILE): hints, hints_v3, specs/hints/API_v3.md; sweep, sweep, specs/sweep/API.md;
      defrag, defrag, specs/defrag/API.md; ckpt, ckpt, specs/ckpt/API.md; admit, admit,
      specs/admit/API.md; placement, placement, specs/placement/API.md. Agents did not get
      the heading; `check18.py` checks this,
      and the log's times (bounded by commit times, plus the tool's reported durations)
      count as reconstructed. Otherwise it is not admitted. For all six agents, the model check rests on the
      log alone; for these four, the agent model is the log's statement that they ran on the session's default model, claude-opus-5-5, corroborated
      only by the commit trailers. Their cover and walk models are the "small" in
      ba0dac1's spec rows.
    - **Clean measure.** On the clean implementation, at the freeze's parent commit, with
      `run3c.sh --addendum clean` (the admission test, run once per target): every arm and S60 on seeds 0 to 49 and the three families'
      witnesses, all passing (no false alarm); output committed in the freeze with the
      commit it ran at, and checked by `check18.py`. An output is valid if that target's
      spec, API, implementation and driver blobs at its commit equal the freeze parent's; a
      replacement freeze reuses valid outputs. A false alarm in the admission test is a clean-measure trace: it uses a repair or
      driver fix within the caps, then the admission test runs once more; a second false
      alarm there means failed. The targets thread's D60 measure uses seeds 0 to 99 of
      D60 and is not rerun except after a repair or driver fix; no other clean runs are
      made before the freeze. After the freeze, only the Runs clause's own clean steps (measures and the
      replay-time replays) can find a clean false alarm, and no other clean run is made; a
      false alarm found there drops that target from every statistic, decided before stage
      1, and the report lists it.
    - **Admission.** A listed spec is admitted, and enters the freeze, when: it is not one
      of item 2's candidates; its reach table (`eval/reach.py`, item 4's schemes and seeds,
      spock 19890ce) passes item 2's gate; it has a rare witness goal (item 12) of some
      of actions, guards or writes; and its implementation passes the clean measure. No implementation of a listed
      spec runs against any mutant before the freeze's stage 1. Hinted handoff (hints_v3) is
      the one admitted exception (earlier implementations and its driver ran against
      mutants, Disclosure). It counts toward none of: Sufficiency's 2 targets, item 14's
      2 deciding targets with rare goals, and item 14's 2 targets with delta > 0. Each
      family's statistic is computed twice, on the target set with hints and without it;
      assessability is judged on the set without it. If hints_v3 is not admitted, only that
      set is computed. In the with-hints set, hints' delta
      enters the mean, the positive sum and the 75% cap, but not the count of 2. Both
      computations use the same stream seed. An assessable family passes only if both pass,
      and otherwise fails.
    - **Freeze.** The addendum freeze is one commit holding `candidates.md`, the admitted
      targets (admission order = their order in `candidates.md`'s implementation-attempts table) with their reach tables,
      weights (`eval/weights/T*`),
      implementations, drivers and mutant sets (item 3: cargo-mutants, `del-freeze`,
      `spec-freeze`, made at the freeze's parent commit; a pool of more than 30 ids sampled as item 2 does,
      30 per pool, "3c:" prefix, `eval/mutants/T-3c.json`), the triage prompt, and the
      patched code with its reproduction check. The freeze is void unless (a) every listed
      model of every listed spec, at the revision its agent started from (or its last
      revision if it has no agent), has committed `eval/reach.py` and `eval/witness_reach.py`
      output at spock 19890ce;
      (b) every spec they make eligible (Implementation) has a logged agent run (spec commit,
      spec and API blob hashes, model, start and end times) or a logged failure; (c) admit
      deep and the second rare-guards spec (placement) are each listed with (a) records, and, if
      eligible, (b) records or a logged failure; (d) `eval/check18.py`, in the freeze, checks (a) to (c), the hashes
      against the recorded commits, that 606e4aa's spec and attempt rows of `candidates.md`
      are kept in order, the prompt blob against ba0dac1, the agent model, the
      cover and walk models named before each agent started, the driver-fix and repair
      counts with their traces, that each driver
      after the four above was committed before its agent, that each spec from ba0dac1 on
      was listed before its first measure, shared action bodies (Target) and the clean
      measure, and passes. `check18.py --pre` (everything but the clean measure), which writes its own blob hash
      into its committed output, runs alone or first in `run3c.sh --addendum clean`; the full `check18.py` runs first in every
      later `run3c.sh --addendum` stage, and the copy in the freeze is byte-identical to the
      one its latest `--pre` run used. The freeze also holds one negative fixture per check above (including
      a transitive share and a prompt differing outside the substitution table) that
      `check18.py` must reject, run as part of its check, and a positive fixture: synthetic
      runs with a hand-computed `report18.json` that `report3c.py --addendum` must reproduce,
      covering Sufficiency, both target sets, the per-family equivalence correction, hints' exclusion from the count of 2 and its
      place in the 75% cap, an overrun, the row-3 pin, the noise floor's run set and the
      stream seed; `check18.py` runs it. `report3c.py --addendum` refuses stage-3 run files
      committed before `eval/triage18.json`, and `run3c.sh --addendum` refuses to replay
      witnesses or walk seeds 10 to 49 against mutants before it and Sufficiency exist;
      each refusal has a negative fixture. No code changes after the freeze. A "freeze run" is stage 1. The triggers read only
      git objects of the freeze commit and the pinned 3c runs, on a fresh clone. Before
      stage 1 starts, only a `check18.py` failure, a fixture failure or the switch-off byte
      reproduction failing voids the freeze, which may then be replaced by Dec 21
      (otherwise the 3c verdicts stand); a replacement reuses the voided freeze's measures,
      corpora R and replay times wherever their input blobs are unchanged, and the report
      lists every voided freeze, its reason and its measures. A clean false alarm after the
      freeze always drops the target (Clean measure) and never voids. Once stage 1 starts
      nothing voids: a failure or defect found later is reported beside the verdicts, which
      stand as the frozen code computes them.
    - **Code.** spock 19890ce and the 3c freeze's harnesses. Allowed changes: target entries
      in xtask and `eval/reach.py`, the new targets' drivers, `eval/check18.py`, and a family filter on
      `cargo xtask eval run` (default: all families, the 3c behaviour); and, reachable only
      through one `--addendum` switch of `eval/report3c.py` and `eval/run3c.sh`: the target
      list, paths and sampling (files `eval/{reach,weights,measure,corpus,mutants,runs}/T*`);
      the stream seed; the Sufficiency test and stage-3 gating below; the with-hints and
      without-hints computations and hints' exclusions (Admission); the per-family
      correction of "equivalent" labels (Runs); the noise floor's run
      set (Statistic); the kill row pinned at
      row 3; output of B for the three families only, to `eval/report18.{md,json}`. With the
      switch off, the patched code must reproduce
      `eval/report3c.json` and `report3c.md` byte for byte from 3c's runs; the check is in
      the freeze.
    - **Runs.** On the admitted targets, on the 3c machine with nothing else
      running for measures: measures (D60 generates and times the families on the clean
      implementation), corpora R and replay times, each made once per target, its first output
      committed before stage 1 and final (a crash is rerun once and logged, and a second crash drops the target; `run3c.sh
      --addendum` refuses any target's stage 1 until every admitted target has them and refuses to overwrite them; these
      witnesses, not the admission test's, govern; wrong-model R and F are built in stage
      3, as in 3c); stage 1 on every viable mutant of its
      sets in every arm and S60 on seeds 0 to 9 (an S60 kill corrects an "equivalent" triage, item 5), then
      triage of contested mutants killed on no seed by three fresh claude-fable-5-2 agents per mutant (one run each, all
      three outputs committed, no rerun),
      whose committed prompt is item 5's three definitions verbatim plus the mutant, spec
      and implementation, and fixes the output format and how the label is parsed; majority label (no majority: real), committed to `eval/triage18.json`
      before any stage 3. Sufficiency is then fixed and not recomputed. Stage 3 then replays only the families (and their corpora R) whose
      Sufficiency is met, on every admitted target, with held-out seeds 10 to
      49 walked against mutants only then; no family's witnesses run against any mutant of an admitted target
      before its Sufficiency is met. Stage 3 is mandatory for such a
      family, and its runs and report are completed and published (pushed to origin) by Jan 11, 2027, 23:59
      UTC; a family whose stage 3 is not completed by then fails. If stage 1 or triage is
      not complete by then, every family takes its 3c verdict. For a family, an "equivalent" label is corrected only by an S60
      kill or that family's own witnesses, so stage 3 runs equivalent-labelled mutants
      through every stage-3 configuration (walk arms, W\*+R and W\*+F on seeds 10 to 49), like
      real ones.
      A crashed run is not counted (the 3a rule's Kill section), as in 3c; a crashed
      stage-3 run is rerun once, and a second crash is not counted.
    - **Sufficiency (per family).** A new target counts for a family when it has a rare
      witness goal of that family and at least 4 real contested mutants that some arm kills
      on some seed of 0 to 9, on a target where the family yields witnesses on the clean
      implementation.
      B is assessable when at least 2 admitted targets count, together with item 14's test
      over 3c's deciding targets plus the admitted ones. Admitted targets are deciding
      targets for items 12 and 14 and enter every family's statistic subject to item 14's
      exclusions.
    - **Statistic.** Item 14 unchanged over that set of targets: control, delta, noise
      floor (replacing item 14's "on 3c's data": computed over 3c's runs plus the admitted
      targets' stage-3 runs, per target set, with and without hints), bar and the
      spread test, as `report3c.py` computes them (a target whose fill overruns T
      contributes p_F = 0 there and delta 0). Targets draw in item 14's order, then admitted ones in
      admission order. Each family's stream is seeded with the FNV-1a hash of "3c+18:B:"
      plus its name.
    - **Verdict.** Row 3 with the new B: pass, stays; fail, moves; insufficient, the 3c
      verdict (One freeze). This is a second look at B for three
      families after 3c's first, and the report says so beside item 15's multiplicity note.
    - **Disclosure.** Written after 3c's results, by the author of 3c's code. Fable reviewed
      this item in rounds graded 2, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4 and 5 (round 16, rev 18; this revision applies its four nits). Its Implementation
      clause (14:51 UTC) was written a minute before the implementations were committed
      (06f3410, 14:52), and ba0dac1 (prompt, specs, APIs) 2.5 minutes before them; their
      agents' times are reconstructed (Implementation). Specs are designed and tuned against
      reach before their agents start; that cannot be pinned. Defrag and ckpt were measured before
      being listed. Sweep shares action bodies with hints (write, deliver, renew, expire,
      pause, resume) yet counts toward the 2-target tests, though hints' kill results are
      known. Byte identity is evaded by renaming an identifier; it catches copies, not
      redesigns. `check18.py` is written by the author of this item; its negative fixtures
      are the only test of it. Two outcomes stay choosable: not
      freezing keeps actions and guards unproven and moves writes (One freeze), and missing
      the Jan 11 stage-3 date fails a family, which moves it; the second can be chosen after
      stage-3 results are seen. Not completing stage 1 or triage by Jan 11 gives every
      family its 3c verdict, a third choice, open after stage-1 data. Placement's first revision (K 7) failed the reach gate and was cut to K 6
      before its agent; spec text is tuned against reach, not against mutants.
      Byte-identical trivial action bodies could bar a spec by accident; none do among the
      listed specs. That the admission test and the D60 measure ran only as often as
      allowed, and that no other clean runs were made, rests on the logs, not on a check, as do the triage agents' single runs and the call
      between a driver fix and a repair.
      The positive fixture's hand computation is also by this item's author.
      - In 3c's runs (Fable's computation with `report3c.py`'s B functions, sufficiency
        bypassed, two_phase out for lack of real contested mutants): actions kills none of
        the 15 real contested mutants (deltas Paxos -0.215, Raft vote -0.024, Multi-Paxos
        -0.057); guards kills 7 (paxos-036, and six on Multi-Paxos, where its delta is 0
        because the saved-walk control kills the same six on all five R's; Paxos +0.337,
        Raft vote -0.064); writes kills only the six on Multi-Paxos, where it overruns T
        (delta 0), and none elsewhere (Paxos -0.943, Raft vote -3.276; report3c: delta
        -1.41, interval [-2.52, -0.68]). With one new target at x, guards needs x >= 3.73
        for the 1-run bar but x <= 1.01 for the spread test, so one target fixes a fail.
        With exactly two new targets at x and y, the bar needs x + y >= 4.73 (guards), 5.30
        (actions) and 9.22 (writes), each at most 75% of the positive sum; a target where
        writes overruns T gives 0, which is foreseeable where writes generation is slow (lsm
        16.6 s against 0.14 s walks).
      - Hinted handoff was designed as a guards target with headroom, and its start state
        was changed after measuring reach. Outside this rule: gate passes (D300, minimum 1);
        a rare actions goal (`truncate_hints`, 0 of 100); rare guards goals at 0, 1 and 2;
        four rare writes goals. `hints.rs` (written from the spec author's brief, which said
        to check preconditions in the spec's order) had 31 viable mutants: 3 contested, each
        killed on 1 of 10 seeds (walk 1 of seed 0), all three killed by the actions, guards
        and writes witnesses, and hints-031, killed on no seed, judged equivalent there.
        `hints_control.rs` (spec only) had 3 contested of 32, all killed by the witnesses.
        Neither may be used; `hints_v3` is the third.
      - The targets thread ran kills on lsm and locks (every viable mutant killed on every
        seed) and measured reach on the specs listed above. Sweep, defrag and ckpt were
        designed after 3c's results for rare writes, actions and guards goals; defrag and
        ckpt were screened before being logged, and ckpt and sweep had uncommitted first
        versions (a 2.1M-state ckpt; a sweep whose branch reached 5.2% of D60 walks). Hinted
        handoff's first start state (in sync) was also uncommitted.
      - The hints_v3, sweep, defrag and ckpt implementations (06f3410, first attempts, no
        repairs; the hints_v3 agent edited one of its own unit tests) came before their
        drivers (8112b9c), so their driver author could see the code. The hints driver
        (f7fad72) also ran in the earlier hints kill runs and serves hints_v3. Josh asked (Dec 7,
        14:58 UTC) for these targets to be proposed to this item. Hints' third API
        (`API_v3.md`) and ckpt's API keep the refusal-order sentence the first brief had.
      - 3c's report lists six problems: four crashed spec mutants (not counted) and two
        "paxos-036 extra walks incomplete" lines, which do not touch B (the other Paxos pair
        kills it on 27 of 40 seeds, over the bar of 12, so it is not a counted kill either
        way).

19. **Amendment to item 16's consequence: a staged lint (written Dec 7, after C's result).**
    Josh approved this in the project chat (Dec 7, 16:36 UTC). C's answer stands:
    unreachable goals become a lint. Item 16's text above stays as frozen; only its last
    bullet's consequence ("a default-on warning of `spock check`") is replaced by two stages.
    The bars below are set before the census runs.
    - **Stage 1, now.** `spock lint` reports a goal `spock check --cover
      actions,guards,writes,conditions` finds unreachable after a complete search as a
      `note` (F0008's levels): it never gates, and `spock check` does not print it by default.
    - **Stage 2, a default-on `warning`,** only when a census passes all three bars below.
      Otherwise the lint stays a note, and the census may be rerun on a later corpus under the
      same bars.
    - **Corpus.** Every model of every `.spock` file in joshvera/spock at a named
      `test-generation` commit, run with `--cover actions,guards,writes,conditions`, a
      budget of 2,000,000 distinct states and a 180 s limit per model. A model whose check
      fails, stops at the budget or the limit reports no finding. The decision counts only
      `specs/` and `examples/`; `redteam/` and test fixtures (regression inputs, odd on
      purpose) are reported apart and never decide. A goal counts once per spec file and
      description, as in item 16 (unreachable on every complete model of the file that lists
      it); `unreachable_within_constraints` and `undefined` goals are reported apart and never
      decide.
    - **Soundness bar: zero wrong findings.** Wrong means some reachable state of the model
      meets the goal. Each finding's model is rerun with `SPOCK_VM=1 --workers 1`; a goal the
      two runs disagree on is wrong. On models that declare a `symmetry`, each finding is
      also checked on a copy of the model with the symmetry removed (when that copy
      completes within the budget). Any wrong finding fails stage 2 outright.
    - **Precision bar: at least half useful, once intended goals are marked.** Each finding
      gets one label, from the rubric of `eval/lint-rubric.md` plus one more:
      **generator artifact**, a write goal whose wrong version is infeasible by construction
      (the kept-old value is pinned by a guard or an invariant, or the variant is equivalent
      to the written expression). Useful = dead code (on a guard, condition or action goal)
      or too narrow. Not useful = dead code on a write goal and generator artifact.
      Intended goals leave the denominator. Useful must be more than half of the rest (a
      tie is not, as in item 16). **Per goal kind** (actions, guards, conditions, writes),
      each judged alone, as F0008 states it; a kind becomes a warning only if it passes.
      Raters as in item 16: three fresh claude-fable-5-2 agents, majority label, no
      majority = intended. Every finding of a rated kind is rated: F0008 allows no verdict
      from a sample. Write goals are not rated (Josh, card, Dec 7 19:18 UTC): F0008 gives
      them no intent form, so they stay a note whatever their precision, and rating them
      could change no outcome.
    - **Marking intended.** A finding is marked intended by F0008's intent form (a model
      that leaves the action, or the property, out), or by a row `intended` in the census
      triage file, joined by goal id; the census fails if a row names a goal that no longer
      fires. Any syntax for marks in a spec is F0008's decision, not this item's.
    - **Floor.** At least 100 complete models, and at least 10 findings over at least 3 spec
      files in `specs/` and `examples/`; fewer is "insufficient", and the lint stays a note.
    - **Disclosure.** Written after C's result (45 goals over 11 targets; the three raters
      unanimous: 32 dead code, 7 too narrow, 6 intended) and after the witness-uses review
      (rev 5) found that all 20 dead-code write goals without `undefined` look infeasible by
      construction. The precision bar's split of dead code by family, and the generator
      artifact label, were chosen knowing that this likely moves most of C's write goals out
      of "useful". The census had not run when this item was committed. **Changed after
      the census ran (Dec 7, Josh's card):** the precision bar went from one bar over all
      findings to one per kind, and write goals went unrated, after the counts were known
      (specs/ and examples/: 515 findings in 58 files, 443 of them write goals) and before
      any finding was rated. One bar over all kinds would have been decided by the write
      goals.
    - **Withdrawn (Dec 8, Josh's decision card).** The census ran at spock `aecf6c7`: zero
      wrong findings, and every rated kind failed the floor (actions 5 useful over 2 files;
      guards 54 of 56 intended; conditions 8 of 11 intended; writes unrated). An adversarial
      review (project report "Unreachable-goal census (Fable adversarial review)") found the
      shipped `dead-action` and `redundant-guard` lints already fire on 5 of 5 action and 48
      of 56 guard findings. So no `unreachable-goal` lint is built, at either stage, and item
      16's consequence is now: no new lint. F0008 records the rejection (spock PR 84).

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
