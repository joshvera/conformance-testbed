# conformance-testbed

A testbed for model-driven test generation with [Spock](https://github.com/leostera/spock):
the model gives the tests, the tests drive the implementation, and `spock trace` checks what
the implementation did against the model. Nothing the model predicts is copied into what a
test observes.

The loop for Paxos (`specs/paxos/paxos.spock`, model `three_acceptors`):

1. `spock check --cover actions --json` gives a shortest behavior ending in each action.
2. A driver (`crates/drivers/paxos`) replays only each behavior's inputs, the action and its
   arguments, through the generated `Driver` trait, against the sans-IO implementation in
   `crates/consensus`.
3. After each step the driver observes the implementation's real state; the run goes to
   `spock trace --require-all-fields`.

Two tiers of generated behaviors:

- **actions**: the shortest behavior ending in each action (`--cover actions`).
- **goals + probes**: also the seek models' coverage goals in the spec, and at every state
  reached, every input is probed. Goals are trap properties derived from the actions'
  guards in unique-cause MC/DC form: one `require` the system decides is false while every
  other require holds, or `!a && b` for a guard `a || b`. Requires the environment decides
  (a message was sent) get no goal, since breaking one is not a valid test (Lamport assigns
  blame per conjunct, Specifying Systems §10.7). An input the implementation takes must be
  a step the model takes, with that action and arguments; an input it refuses must change
  nothing.

`cargo xtask mutants` seeds known Paxos bugs and reports which tier catches them:

| mutant | bug | actions | goals + probes | + strict |
|---|---|---|---|---|
| accept-below-promise | an acceptor votes in a ballot lower than one it promised | missed | caught | caught |
| promise-on-equal | an acceptor promises again in the ballot it joined (>= for >) | missed | caught | caught |
| promise-omits-vote | a 1b message leaves out the acceptor's last vote | missed | caught | caught |
| ignore-highest-vote | a leader proposes any value after a quorum member voted | missed | caught | caught |
| vote-keeps-old-ballot | a vote doesn't update max_vbal | caught | caught | caught |
| propose-twice | a leader proposes a second value in its ballot | missed | caught | caught |
| propose-without-quorum | a leader proposes once any quorum member promised | missed | caught | caught |
| refusal-with-effect | a refused stale 2a still overwrites the last vote | missed | caught | caught |
| refuse-skipped-ballot | an acceptor refuses a prepare the model allows | missed | missed | caught |

The last one is a refusal of an input the model enables. **+ strict** catches it: when
the implementation refuses a probe, the harness appends a line with only the probe's action
and arguments, no state, and asks `spock trace` whether the run still matches. If it does,
the model enables that input there, and the refusal fails the test. The driver refuses only
what the model's environment requires refuse too (an unsent message), so the correct
implementation passes strict mode with no false alarms. With hidden actions or partial
observations, a match means "enabled in some state the run could be in", which is too weak
a reason to fail; this check is exact only for fully observed runs like these.

The strict tier takes about 10 s. The goals tier runs 9 behaviors (at most 8 steps) and its probes in about 3 s, nearly all
of it in `spock trace` subprocesses.

`crates/drivers/paxos/src/generated.rs` is `spock types --lang rust` output, checked in;
a test fails when it is stale.

## Multi-Paxos

`specs/multipaxos/` lifts Spock's port of tlaplus/Examples' MultiPaxos-SMR (3 replicas, one
write and one read, ballots 1-2; 1.5M states) so each replica's step names the message it
handles. `crates/consensus/src/multipaxos.rs` is a sans-IO replica; `cargo xtask mutants
multipaxos` seeds 11 bugs. No hand-written searches here: only what `--cover` generates.

| Tests | Caught |
|---|---|
| A shortest behavior per action (`--cover actions`) | 1 of 11 |
| + one search per guard (`--cover guards`), trying the input it disables | 7 of 11 |
| + strict | 7 of 11 |
| + every input tried after every step, strict | 9 of 11 |

Unlike Paxos, guards aren't enough here. The bugs the guard searches miss are in what a
step writes (a new leader re-proposing the lowest-ballot vote, an empty slot a reply voted
in left empty, accepting slots left accepting under a new ballot) or deep refusals (a
follower refusing slot 2's commit notice). Missed by every guard tier: `peak-lowest-vote` and
`refuse-later-notice`, whose states no generated behavior reaches. (A twelfth mutant,
`lead-known-ballot`, was dropped as equivalent: a known ballot always has a prepare, so the
driver refuses the input either way and no test can tell it apart.)

## What actions write

Guards say when an action may step, not what it writes. `spock check --cover writes` (spock
branch `test-generation`, from [PR 8](https://github.com/joshvera/spock/pull/8)) takes each
expression a step computes, including inside the functions it calls, and plausible wrong
versions of it: a bound off by one, `>=` for `<=`, `min` for `max`, a condition, filter,
branch or update left out, an update left out only once set, a read of the state replaced
by its initial value. For each, it finds a shortest behavior to a state where the action
takes an input and the wrong version would write something else, and pins the inputs only.
The tier **guards + writes, strict** replays those beside the guard witnesses, strictly, and
`spock trace` judges what the implementation wrote.

| | Paxos (12 bugs) | Multi-Paxos (11 bugs) |
|---|---|---|
| A shortest behavior per action | 1 | 1 |
| + one search per guard, strict | 8 | 7 |
| + every input tried after every step, strict | 10 | 9 |
| guards + writes, strict (no probes) | **11** | **10** |

Paxos gained three write bugs for this (`vote-skips-promise`, `vote-keeps-old-value`,
`lowest-vote-wins`). The writes tier catches what probing every input missed:
`vote-keeps-old-value` (a second vote keeps the first value: only `keep-old-when-set` asks
for an acceptor that voted once and then votes for another value), and on Multi-Paxos
`forget-voted-slot`, `prepare-keeps-accepting` and `refuse-later-notice` (a write goal on
`handle_commit_notice` reaches slot 2's notice). Left, and caught with more ballots:

- `lowest-vote-wins` and `peak-lowest-vote`: no state of these models tells highest from
  lowest. With one or two ballots, every vote a leader hears of for a slot is from one
  ballot. `--cover writes` reports those goals as "same as the model at these bounds".
  Multi-Paxos's `three_ballots` model (a third ballot, searched to 600,000 states, about
  5 minutes) reaches the `>=`-for-`<=` goal in 12 steps, and the tier **writes at 3
  ballots** catches `peak-lowest-vote` with it (run for that mutant only). With three
  ballots the spec's `linearizable` invariant is violated in 20 steps, as TLC finds in the
  original TLA+ MultiPaxos-SMR too: a commit notice carries only the slot, so a stale
  leader can commit its own command over the chosen one. That model checks only `type_ok`.

`--cover writes` on Multi-Paxos `small` has 70 goals, 64 reached, in about 70 s.

## Refusals under hidden actions

`specs/lossy/paxos_lossy.spock` is the Paxos spec over a lossy network: 1a and 2a messages
have in-flight copies beside the sets ever sent, and the network may lose a copy
(`lose_1a`, `lose_2a`) or resend a lost 1a (`resend_1a`). Three models share one state graph
(52,001 states, 13x Paxos's): `lossy` hides all three network actions, `lossy_retransmit`
hides only resends, and `lossy_visible` hides nothing and is the ground truth. One execution
gives two logs, the model's (hidden steps left out) and its twin (every step), and on the
twin, fully observed, strict mode is exact. `crates/drivers/lossy` drives
`consensus::lossy::Network` under Paxos; its `generated.rs` comes from `lossy_visible`, as
`spock types` leaves a model's hidden actions out.

`cargo xtask refusals` seeds five refusal bugs and probes every input after every step of
the generated witnesses, with three fault policies, and scores each refusal under every
candidate verdict against the twin: A1, today's strict trick on the model's log; A2, spock
`goal-check`'s `Session::enabled` (no CLI; with full observation it is A1); A2d, enabled at
the last logged line with no hidden steps; A3, enabled in all states of the hidden closure
(searched on the implementation, each step checked against the twin); A4, RFD0017's static
rule over a hand-written footprint table; A5, strict mode refused, plus lints. Records go
to `target/refusals/<mutant>.jsonl`. Under `lossy`:

| | caught (of 5) | false blames, correct impl. (P0 / P1) | inconclusive |
|---|---|---|---|
| A1 naive (= A2) | 5 | 13 / 43 | 0% |
| A2d direct | 4 | 0 / 36 | 0% |
| A3 closure | 2 | 0 / 0 | 7% |
| A4 static | 2 | 0 / 0 | 80% |
| A5 lints | 0 (0 warnings) | 0 / 0 | - |

A4 never disagrees with the truth or with A3 where it claims exact, but decides 20% of
refusals (the rule asks 25%). Under `lossy_retransmit` it decides 78%, and A3 catches a bug
it misses. Either way RFD0017 Q3's rule gives (b): lints first, with strict-under-hidden
served dynamically. The full tables are `cargo xtask refusals` (about 6 minutes, or
`--fold` to reprint).

## TypeScript

`ts/` is the Paxos loop again in TypeScript: a port of `crates/consensus`'s Paxos, a driver
against `spock types --driver` (an `Action` union, an async `Driver`, `dispatch`,
`Action.all()`), and Vitest tests that replay `--cover actions|guards` behaviors and check
the observed runs with `vitest-spock`'s `checkTrace`. Its mutants score as the Rust ones do:

| tier | caught |
|---|---|
| action witnesses | 1 of 9 |
| guard witnesses, strict | 8 of 9 |
| + every input of `Action.all()` probed | 9 of 9 |

    cd ts && bun install
    SPOCK_BIN=../../spock/target/release/spock npx vitest run
    SPOCK_BIN=../../spock/target/release/spock npm run mutants

## Running

Needs a `spock` built from the `test-generation` branch of
[joshvera/spock](https://github.com/joshvera/spock) (`--cover actions|guards|conditions`,
`types --lang rust`, and `types --driver` from its `types-ts-driver` branch), on the `PATH` or as `$SPOCK_BIN`. Reports are cached in the system's
temporary directory by binary, spec and arguments.

    SPOCK_BIN=../spock/target/release/spock cargo test
    SPOCK_BIN=../spock/target/release/spock cargo xtask mutants [paxos|multipaxos [MUTANT...]]

## Layout

- `specs/paxos/`: the Paxos spec, with message delivery lifted into action parameters so a
  test can name which message is delivered (same state graph as Spock's `specs/paxos.spock`).
- `crates/consensus`: sans-IO protocols.
- `crates/harness`: runs the checker, records observed runs, checks them.
- `crates/drivers/paxos`: the Paxos driver and its replay tests.
- `specs/multipaxos/`, `crates/drivers/multipaxos`: the same for Multi-Paxos.
- `specs/lossy/`, `crates/drivers/lossy`, `crates/consensus/src/lossy.rs`: Paxos over a
  lossy network, and the refusals testbed (`harness::refusals`, `tests/refusals.rs`).
- `crates/xtask`: `cargo xtask mutants` and `cargo xtask refusals`.
- `ts/`: the Paxos port, its generated TypeScript driver, and Vitest replay tests.
