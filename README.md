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
multipaxos` seeds 12 bugs. No hand-written searches here: only what `--cover` generates.

| Tests | Caught |
|---|---|
| A shortest behavior per action (`--cover actions`) | 1 of 12 |
| + one search per guard (`--cover guards`), trying the input it disables | 7 of 12 |
| + strict | 7 of 12 |
| + every input tried after every step, strict | 9 of 12 |

Unlike Paxos, guards aren't enough here. The bugs the guard searches miss are in what a
step writes (a new leader re-proposing the lowest-ballot vote, an empty slot a reply voted
in left empty, accepting slots left accepting under a new ballot) or deep refusals (a
follower refusing slot 2's commit notice). Missed by every tier: `peak-lowest-vote` and
`refuse-later-notice`, whose states no generated behavior reaches, and
`lead-known-ballot`, which the driver makes unobservable (a known ballot always has a
prepare, so the driver refuses it as taken).

## Running

Needs a `spock` built from the `test-generation` branch of
[joshvera/spock](https://github.com/joshvera/spock) (`--cover actions|guards|conditions`,
`types --lang rust`), on the `PATH` or as `$SPOCK_BIN`. Reports are cached in the system's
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
- `crates/xtask`: `cargo xtask mutants`.

## Did a replay get where its case was pinned?

`spock trace --cover guards` (fork branch `trace-goals`) also reports where each guard goal
held in the run it checks. `cargo xtask runs multipaxos DIR` keeps every guard-tier run for the
implementation and each mutant (the harness writes them when `$HARNESS_RUNS` is set), and
`scripts/hit_rate.py specs/multipaxos/multipaxos.spock small short_circuit DIR/*` says, per
run set, how many guard cases held their own goal after their last line. On Multi-Paxos: 22 of
22 for the implementation and 10 mutants, 19 of 22 for the two mutants whose failing cases
stop early. The mutants no guard case catches reach every goal; their bugs are in what a step
writes. Pass the form `spock check --cover guards` reports (Multi-Paxos falls back to
`short_circuit`); checked as unique-cause goals, the same runs reach only 11 of 22.
