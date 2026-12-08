# Quiescence (F0009) to 5/5: pre-registration

Written Dec 8 2026 before any code or run for the six items below, the "path to 5/5" list of
the second adversarial review (project report "Quiescence F0009 path to 5-5 (Fable)"). Starting
points: spock PR 88 at b0a90b3, this repository's PR 29 at 62f7732. The job queue's own
pre-registration and results stay in [`specs/jobs/PREREG.md`](../../specs/jobs/PREREG.md).

The claim these items test, and the only one: **on a rig that certifies idleness, an `Idle`
where `owes` is `All` is a sound failure; it finds stuck-with-owed-work bugs the runs reach,
with no per-target oracle, including when the run could be in several states, with a measured
inconclusive rate.** Livelock, delays the model allows, wall-clock rigs and real schedulers
are out of the claim (F0009 §6).

Every countable result line records the spock commit `spock --version` reports (item 5).
A bar below is met or not; nothing is re-run to meet it. Changes after a run are reported as
such and do not count for the bar they were made after.

## Item 5: provenance

- `spock --version` prints the commit it was built from, and `-dirty` for a tree with
  uncommitted changes.
- The measurements write that string into every result line, read from `$SPOCK_BIN`, not from
  a variable set by hand.

**Bar:** every countable result line names a clean commit on PR 88's branch.

## Item 6: reach

Every mutant (items 1 and 2, and the v2 bugs) records when a run executes its mutated code
(its site), on the run's system or any copy of it. A run *reaches* a mutant if it does.

**Bar:** every kill rate is reported beside its reach (runs reaching / runs), and no run kills a
mutant it didn't reach (a kill without reach means the instrumentation is wrong).

## Item 3: differential test of `owes`

`redteam/engine/owes_diff.py` in spock generates random small models: two variables over 0..2
and one Bool; one driven action, two hidden environment actions, two visible own actions and
one hidden internal action, each with a random guard and update; a random set of weak or strong
fairnesses over system actions, sometimes over a closure of two of them. For each model it
draws a random trace of up to 4 lines and asks `owes` after each line. A Python oracle computes
the same frontier F (the line's state closed under hidden steps) and, for each c in F, whether
some behavior from c taking only environment steps (then stuttering, or forever) satisfies the
system's fairness, by the Emerson–Lei fair-SCC rule. Truth: c owes iff no such behavior exists.

Bars, over at least 10,000 models that load:

1. **Soundness:** 0 queries where spock says `All` and some c in F has a fair
   environment-only behavior.
2. **Soundness of `None`:** 0 queries where spock says `None` and some c in F owes.
3. **Oracle check:** on at least 500 random (model, c) pairs, spock's own liveness checker,
   run on a derived model (init c, next the environment actions, the system's fairness,
   property `eventually(false)`), agrees with the Python oracle on whether a fair behavior
   exists: 0 disagreements.
4. **Generator sanity:** at least 95% of generated models load.
5. Reported, no bar: incompleteness, the share of queries where every c truly owes and spock
   does not say `All`.

## Item 4: the cycle rule

Replace "a candidate whose environment closure has a cycle doesn't owe" with the fair-cycle
decision of item 3's oracle, in the engine, over the environment-closure graph, with a state
budget past which the candidate is not owing.

**Bars:** item 3's bars 1–3 hold with the new rule, and its incompleteness (bar 5) is 0 for
models within the budget. If the engine cannot give the closure's edges at reasonable cost,
the fallback is to keep the rule and count the fork's specs where it fires; that fallback does
not meet this item.

## Item 1: a rig with hidden steps

`specs/relay/relay.spock`: a client sends requests (`send(k)`, driven), a lossy network may
lose them (`lose(k)`, hidden, environment), the server receives them (`deliver(k)`, hidden,
the system's), replies (`reply(k)`, own) and the client retransmits a lost request
(`retransmit(k)`, own) at most twice. One weak fairness per request over the system's steps on
it. The rig logs the client's fields (pending, done, tries) and not the network's or the
server's inbox, so the run could be in several states after a send. A second rig mode logs the
inbox too. An in-process client, network and server on a virtual clock (`consensus::relay`);
losses are seeded.

Runs as for the job queue: action witnesses × worker seeds 0..20 plus 20 walks of 30 steps on a
three-request model, per subject; arms W and W0.

Bars:

1. 0 clean failures over 1,000 runs (W).
2. Frontier larger than 1 on at least 30% of clean waits that end `Idle`.
3. Inconclusive at most 25% of clean waits.
4. At least one item-2-style mechanical mutant of the relay killed as quiescent on a wait whose
   frontier has more than one state.
5. At least one mechanical mutant whose W outcome is only inconclusive with the inbox unlogged
   is killed as quiescent with the inbox logged.

## Item 2: mechanical mutants with a ground-truth label

`eval/quiescence/mutate.py` writes every single-statement deletion (an expression statement
that is not a `let` or a `return`) and every negation of an `if`/`while`/`match` guard condition
in the clean job-queue worker (`consensus::jobs_m`, a copy of the clean worker) and in the relay
server and client, as switchable mutants with a site marker (item 6). Generated and committed
before any harness run on them.

Labels, by exhaustive small-scope exploration with a hand-written oracle and no harness or
spock: every input sequence of length at most 6 over {enqueue a, enqueue b, enqueue c, one
step, drain} (relay: its own alphabet), worker seeds 0..10. In precedence order: **crash**
(panics), **unsafe** (a step or an enqueue answer a hand reference rejects), **busy** (a drain
passes 500 steps), **silent** (after a drain, a known job is not done; relay: a pending request
is neither done nor given up), **equivalent** (none of these). Committed before the W runs.

Bars (job queue; relay reported the same way):

1. W kills at least 90% of the silent mutants, as `Quiescent`.
2. W kills 0 equivalent mutants (any kind).
3. Every silent mutant W misses is explained as not reached (item 6) or as a limit F0009 §6
   lists.

Reported, no bar: what W does to crash, unsafe and busy mutants, and W0 on all of them.

## Re-review

When the six are done, a fresh adversarial review grades the result against this file.

## Results (Dec 8 2026)

*Seeds come in pairs:* `Luck::new` and the job queues take `seed | 1`, so 1,000 relay runs are
750 distinct, each 120-run cell is 70 distinct, and the labels' 10 seeds are 5. The two relay
measurements share process-wide wait counters: run them with `--test-threads=1` to reproduce
the counts (verdicts don't depend on it). The re-review (project report "Quiescence F0009 5-5
re-review (Fable)") reproduced every line and graded 4.5/5.

Added after the runs; the text above is unchanged since c702c0c. Result files are in
[`results/`](results/). Commits: spock 221b648 (PR 88's branch) unless stated, this repository
eb0baf0 (measurement code and results), labels committed at 9acb42b before any W run on
mechanical mutants. fuzztla, TLC and Apalache are not involved.

| Item | Bars | Met |
|---|---|---|
| 5 provenance | every line names a clean commit | yes |
| 3 differential `owes` | 1–4 | yes (all four) |
| 4 fair-cycle `owes` | 3's bars, 0 incomplete | yes |
| 1 hidden-step rig | 1–5 | 1, 3, 4 yes; **2 and 5 no** |
| 2 mechanical mutants | 1–3 | yes (all three) |
| 6 reach | reach beside every kill rate, no kill without reach | yes |

**Item 5.** `spock --version` prints `spock 0.13.0 (221b648)`; every result line below records
the commit it read. Item 3 ran at c52e5f5 and item 4 at 06c40c0; 221b648 differs from 06c40c0
only by a clippy fix.

**Item 3** (`results/item3-summary.json`, spock c52e5f5, the earlier cycle rule). 10,000 of
10,000 models loaded; 30,581 queries; 0 unsound `All`, 0 unsound `None`, 0 frontier
mismatches; the liveness checker agreed with the Python oracle on 500 of 500 derived models.
Incompleteness: of the 10,003 queries where every candidate truly owes, 3,071 (30.7%) were not
`All`, all from the cycle rule calling an environment cycle not owing.

**Item 4** (`results/item4-summary.json`, spock 06c40c0). The engine's `owes` now searches the
environment-step graph from each candidate for a fair component (Emerson–Lei), budget 10,000
states. The same 10,000 models and 30,581 queries: 0 unsound, 0 incomplete, 500 of 500 oracle
agreements.

**Item 1** (`results/item1-relay-clean.jsonl`, `results/item2-relay.jsonl`).

1. Clean relay, arm W, 1,000 runs (5 action witnesses × seeds 0..100, 500 walks of 30 steps on
   the three-request model): **0 failures**.
2. Of 15,540 waits, all ending `Idle`, 3,358 (**21.6%**) had a frontier of more than one state.
   **Not met** (bar 30%).
3. Inconclusive: 3,358 of 15,540 waits (**21.6%**). Met (bar 25%). On the clean relay every
   several-state `Idle` was inconclusive and every single-state one settled, so bars 2 and 3
   pull against each other on a clean system, as the review of this file predicted.
4. Mutants 3 (the client never arms its retry timer) and 15 (the retry check negated) were
   killed as quiescent in 108 of 120 runs each, every kill on a frontier of more than one
   state. Met.
5. The inbox-logged arm gave the same counts as the client-only arm on all 19 mutants and
   every count. **Not met.** *Corrected after review:* the cause is in `owes`, not the rig.
   After the idle line, `owes` closes the frontier under every hidden step, the server's
   `deliver` included, so a state with the request in the inbox returns after the rig logged
   the inbox empty, and that is the candidate that owes. Logging the inbox therefore cannot
   narrow an idle frontier today. No generated mutant strands a request in the inbox either
   (`mutate.py` doesn't mutate the `if let` that pops it), so the bar would fail even with
   the fix.

Deviations from the item's text: the relay retransmits at most once, not twice (its field is
`retried`, not `tries`); replays run with `strict=false`, which `spock trace` requires for a
model with hidden actions; one harness run on relay mutant 3 (the unit test
`a_client_that_never_retransmits_is_quiescent`) ran before the labels were committed.

**Item 2** (`results/item2-jobs.jsonl`, `results/item2-relay.jsonl`; 120 runs per mutant and
arm: 5 action witnesses × seeds 0..20 plus 20 walks).

| | job queue (25) | relay (19) |
|---|---|---|
| silent: W kills as quiescent | 4 of 4 | 2 of 2 |
| equivalent: W kills | 0 of 12 | 0 of 8 |
| unsafe: W kills (any kind) | 8 of 8 | 6 of 7 |
| busy | 1: 328 busy waits, no failure | 1: stopped by the spin guard in 85 runs |
| crash | none | 1: the system panics in 103 runs |
| W0 kills of silent mutants | 0 | 0 |

Bars 1 (6 of 6 silent mutants killed, 100%), 2 (0 of 20 equivalent killed) and 3 (no silent
mutant missed) are met. Relay mutant 3 was reached in 120 runs and killed in 108; in the other
silent mutants every run that reached the site was killed, as quiescent. *Added after review:*
the six are four distinct behaviours (job queue 2 and 3 give identical rows, as do relay 3 and
15), and relay 3 was the smoke-tested mutant. Of the 20 equivalent mutants, 6 are never
executed, 4 edit the random generator and 3 stop the client transmitting, which loss permits. The relay's unsafe mutant 9 (the server drops what it receives) was inconclusive in
every run: to the model it is the network losing every request, which the model allows. The
reference labelled it unsafe because it judges a retransmission against the network as it was
before a step that both delivers the request and fires the timer.

Generation note: `mutate.py` also inserts a spin guard (`mutant::spin()`, at most 10,000 passes
of a loop per run) into every loop, added after the first labelling run hung on relay mutant 14
and before the labels were written. A mutant stopped by it is labelled busy.

**Item 6.** Every line of `item2-*.jsonl` and `item6-v2-reach.jsonl` records `reached` and
`kills_unreached`; `kills_unreached` is 0 on all 125 lines. Unreached mutants: job queue 20–24
(the `force_*` hooks no run calls, all equivalent) and relay 6 (the `continue` after an inbox
request the client no longer waits for). The v2 bugs now mark when their deviation runs
(`jobs_v2`, 5 lines); rerun at 221b648 they give the committed v2.1 kill counts exactly:

| v2 bug | W runs reaching | W kills (all quiescent) |
|---|---|---|
| LostWakeup | 120 | 13 |
| RetryNotArmed | 85 | 85 |
| StopsEarly | 98 | 0 |
| LostTimer | 120 | 64 |
| NeverGivesUp | 108 | 0 |

StopsEarly runs in 98 runs and is never killed: its retry timer still wakes the worker, so it
only delays, which the model allows (F0009 §6). NeverGivesUp is a livelock, outside the claim.
LostWakeup's deviation runs in every run but loses a wakeup in only 13; reach here is execution,
not infection.

## Amendment 1 (Dec 8 2026, written before any code for it)

After the re-review graded the results above 4.5/5. Owner's goal: 5/5. Everything here is new
runs under new bars; nothing above is re-scored. Spock commits as PR 88's branch (now RFD
F0010; F0009 is past properties) at the time of each run.

**A1. Idle frontier.** After the harness's idle observation line, `owes` will no longer close
the frontier under the system's hidden steps: an idle system takes none (F0010 §3.3). It still
closes under them after any other last line, where the system may have moved unseen. Bars:
(1) `owes_diff` gains an idle variant (the trace ends with an unnamed line; the oracle closes
the matched states under environment steps only): 0 unsound answers over at least 2,000 models,
0 disagreements on at least 500 liveness-checker checks; (2) relay item 1 re-measured, bars 1
and 3 of item 1 as written, bar 2 reported only (it conflicts with bar 3 on a clean system, as
the re-review found); (3) bar 5 of item 1: at least one generated relay mutant that is only
inconclusive with the client logged is killed as quiescent with the inbox logged.

**A2. Differential coverage.** `owes_diff` gains, each over at least 2,000 models with 0
unsound answers as the bar: fairness over a binder (`all k: {0,1} { weakly_fair(..k..) }`);
lines that log only some fields; and the budget path (an environment counter whose graph from a
candidate exceeds 10,000 states, where `owes` must not answer `All`). Incompleteness reported.

**A3. Mutants and seeds.** `mutate.py` gains three operators: an `if let`/`while let` whose
scrutinee becomes `Default::default()` (never matches an `Option`), a relational boundary flip
(`<`↔`<=`, `>`↔`>=`, one per operator occurrence in a guard), and deletion of a bare `return;`.
The job queue's `force_*` hooks are left out (`--skip force_`). Seeds become distinct
(`Luck` and the mutated job queue use `2 × seed + 1`; the v1/v2 workers keep `seed | 1`, so
their committed results stay reproducible). The relay retransmits at most twice, as item 1
originally registered (field `tries`). Labels as item 2, regenerated and committed before any
W run. Bars, over both modules together:

1. W kills at least 90% of the silent mutants, as `Quiescent`.
2. W kills 0 equivalent mutants.
3. At least 8 distinct silent behaviours, where two silent mutants are the same behaviour iff
   their W outcome (pass, or the failure kind) is equal in every run; reported with the
   Clopper–Pearson 95% lower bound of the kill rate over behaviours.
4. Every silent mutant W misses explained as unreached or a F0010 §6 limit.

Reported, no bar: kills by kind, W0, reach, and how often a several-state idle frontier had
candidates that owe and candidates that don't.

## Amendment 1 results (Dec 8 2026)

Spock ed9a4cf (PR 88's branch: `owes` after an idle line, `owes_diff` variants). Testbed
d4dc3cd for the measurement lines, which record it (`testbed`); labels committed at ccc4263
before any W run. ff55c37 then gave the job queue's arm D hooks a default, which W and W0
don't use. Result files `results/a1-*`.

| Bar | Result | Met |
|---|---|---|
| A1.1 idle `owes` | 2,000 models, 8,164 queries, 0 unsound; 500 of 500 oracle checks agree | yes |
| A1.2 clean relay | 0 failures in 1,000 runs, all with distinct seeds; inconclusive 1,378 of 15,560 waits (8.9%, was 21.6%); several-state 8.9% (reported) | yes |
| A1.3 bar 5 | relay mutant 7 (the server never takes from its inbox): 0 kills with the client logged (1,156 inconclusive waits); 120 of 120 runs killed with the inbox logged, 18 as quiescent (6 on a several-state frontier), the rest as a retransmission the logged inbox forbids | yes |
| A2 binder | 2,000 models, 6,987 queries, 0 unsound, 500/500 | yes |
| A2 partial lines | 2,000 models, 6,164 queries (5,034 with more than one candidate), 0 unsound, 500/500 | yes |
| A2 budget | 2,000 models past the 10,000-state budget: `all` 0 times | yes |
| A3.1 silent killed | 8 of 8 (job queue 5, relay 3), all as quiescent | yes |
| A3.2 equivalent killed | 0 of 16 | yes |
| A3.3 distinct behaviours | **4** (job queue {2, 4, 5} and {14, 18}; relay {3, 19} and {23}); Clopper–Pearson 95% lower bound of the kill rate over behaviours 39.8% | **no** (bar 8) |
| A3.4 misses explained | no silent mutant missed | yes |

No run killed a mutant it didn't reach (0 over all 117 mutant lines); relay 9 (the `continue`
after an unanswered inbox request) is the only unreached mutant. W0 killed no silent mutant.
In the idle variant spock's frontier was wider than the oracle's in 188 queries: spock lets an
unnamed line follow any step, the oracle only hidden steps, which is what an idle line means; a
wider frontier makes `all`/`none` rarer, never wrong. Unsafe mutants W did not kill: relay 7, 8
and 13 (with the client only logged, each looks like loss to the model) and relay 20 in 42 of
80 reaching runs.

Reading: the single-statement operators on these two small systems produce four ways of
leaving work stuck (no wakeup, no worker, no timer, no retry), each killed as quiescent. Bar A3.3 asked for eight and the generator produced four, so the
recall claim stands on four behaviours, lower bound 39.8%.

### Corrections after the amendment's review (Dec 8 2026)

The review (project report "Quiescence F0010 amendment 1 review (Fable)", 4.75/5) reran every
line identically and found these; they change no reported count.

- **What the idle fix did.** A control with the old closed frontier (`{"owes": true}` after the
  idle line; the review's run) gives the same verdicts on every W and W0 line, the clean line
  and mutant 7's bar-5 kills included. The drop from 21.6% to 8.9% inconclusive comes from the
  two-retransmission relay and the distinct seeds, not the idle frontier, and A1.3's kill comes
  from the never-match operator and the logged inbox. What the fix changed is the inbox arm's
  counts: inconclusive waits become settled on 14 mutants (mutant 6: 1,156 to 0).
- **Wider frontiers:** 188 of the 2,000 idle-line queries, not "188 of 8,164".
- Unsafe mutants 8 and 13 survive the inbox arm too.
- **Operators:** `break;` deletion was added beside `return;` (no site exists); the boundary
  flip skips comparisons whose operands contain a closure (`at <= t` in the relay's match
  guard).
- **Budget.** Past the budget `owes` said `none` where the truth is `all` on about a quarter of
  the budget models (the review, capping the counter below the budget). Fixed in spock c3c70c4:
  a candidate past the budget is `undecided` and makes `holds` `some`, so the wait counts as
  inconclusive; `results/a1-owes-budget-undecided*`: 2,000 of 2,000 models answer `some` with
  the candidate undecided. Also in c3c70c4: `{"owes": "idle"}` after a named line is refused,
  since `Last::Idle` is only sound after the unnamed idle line (the harness always pushes one).
- **The recall claim** rests on four silent behaviours of two systems written for this RFD
  (lower bound 39.8%). Supported: `owes` is sound, and the harness kills each of the four ways
  these systems strand work. Not supported: high recall on systems in general.

## Follow-up work (Dec 8 2026)

The claim stays narrowed: `owes` is sound, and the harness kills the four silent behaviours
measured above. High recall is not claimed. Earning it needs a third system that was not
written for this evaluation, pre-registered the same way as amendment 1. Josh chose on Dec 8
to merge with the narrowed claim and to leave the third system as follow-up work.
