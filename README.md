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

## Random prefixes (prototype)

Shortest witnesses always take the most direct route, so in Paxos ballots are used in order
and `refuse-skipped-ballot` is caught only in strict mode. `spock check --walk-seed N
--walk-steps L` (the `random-prefix` branch of joshvera/spock) makes each witness a seeded
random walk of L steps, then a shortest suffix from the walk's end to the goal.
`cargo xtask walk SEEDS L...` reports how many of seeds 1..=SEEDS catch each mutant,
non-strict, with the actions' witnesses only and with the guard tier's:

| mutant | actions L=2 | actions L=4 | actions L=8 | actions L=16 | guards L=2 | guards L=4 | guards L=8 | guards L=16 |
|---|---|---|---|---|---|---|---|---|
| accept-below-promise | 0/30 | 0/30 | 0/30 | 0/30 | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) |
| promise-on-equal | 0/30 | 0/30 | 0/30 | 0/30 | 30/30 (1) | 19/30 (1) | 6/30 (2) | 0/30 |
| promise-omits-vote | 0/30 | 0/30 | 12/30 (2) | 15/30 (2) | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) |
| ignore-highest-vote | 0/30 | 0/30 | 0/30 | 0/30 | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) |
| vote-keeps-old-ballot | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) |
| propose-twice | 0/30 | 0/30 | 0/30 | 0/30 | 30/30 (1) | 30/30 (1) | 30/30 (1) | 30/30 (1) |
| propose-without-quorum | 0/30 | 0/30 | 0/30 | 0/30 | 30/30 (1) | 30/30 (1) | 28/30 (1) | 29/30 (1) |
| refusal-with-effect | 0/30 | 0/30 | 0/30 | 0/30 | 30/30 (1) | 30/30 (1) | 23/30 (1) | 30/30 (1) |
| refuse-skipped-ballot | 10/30 (1) | 20/30 (1) | 19/30 (1) | 19/30 (1) | 10/30 (1) | 23/30 (1) | 19/30 (1) | 19/30 (1) |

(30 seeds; the cell is the catching seeds and the first one.) Without a walk, the guard tier
catches every mutant but `refuse-skipped-ballot`. The walk catches it on about two seeds in
three at L >= 4, without strict mode, but long walks lose `promise-on-equal`, whose guard
goal needs a promise in the ballot the acceptor already joined: from a lived-in state the
shortest suffix finds a lower ballot instead. A sample of walks should keep the shortest
witness as seed 0. No false alarms on the correct implementation at any length.

## Running

Needs a `spock` built from the `types-rust` branch of
[joshvera/spock](https://github.com/joshvera/spock) (which carries `--cover actions` and
`types --lang rust`), on the `PATH` or as `$SPOCK_BIN`:

    SPOCK_BIN=../spock/target/release/spock cargo test
    SPOCK_BIN=../spock/target/release/spock cargo xtask mutants

## Layout

- `specs/paxos/`: the Paxos spec, with message delivery lifted into action parameters so a
  test can name which message is delivered (same state graph as Spock's `specs/paxos.spock`).
- `crates/consensus`: sans-IO protocols.
- `crates/harness`: runs the checker, records observed runs, checks them.
- `crates/drivers/paxos`: the Paxos driver and its replay tests.
- `crates/xtask`: `cargo xtask mutants`.
