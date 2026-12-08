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
