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
- **goals + probes**: also the seek models' coverage goals in the spec (trap properties
  derived from the actions' guards: a state where a `require` blocks an input, or where a
  guard's second disjunct holds), and at every state reached, every input is probed. An
  input the implementation takes must be a step the model takes, with that action and
  arguments, which catches an implementation that allows more than the model.

`cargo xtask mutants` seeds five known Paxos bugs and reports which tier catches them:

| mutant | bug | actions | goals + probes |
|---|---|---|---|
| accept-below-promise | an acceptor votes in a ballot lower than one it promised | missed | caught |
| promise-on-equal | an acceptor promises again in the ballot it joined (>= for >) | missed | caught |
| promise-omits-vote | a 1b message leaves out the acceptor's last vote | missed | caught |
| ignore-highest-vote | a leader proposes any value after a quorum member voted | missed | caught |
| vote-keeps-old-ballot | a vote doesn't update max_vbal | caught | caught |

The goals tier runs 7 behaviors (at most 8 steps) and its probes in about 3 s, nearly all of
it in `spock trace` subprocesses.

`crates/drivers/paxos/src/generated.rs` is `spock types --lang rust` output, checked in;
a test fails when it is stale.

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
