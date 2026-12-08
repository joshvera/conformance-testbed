# conformance-testbed

A testbed for model-driven test generation with [Spock](https://github.com/leostera/spock):
the model gives the tests, the tests drive the implementation, and `spock trace` checks what
the implementation did against the model. Nothing the model predicts is copied into what a
test observes.

The loop for Paxos (`specs/paxos/paxos.spock`, model `three_acceptors`):

1. `spock check --cover guards --json` gives, for each guard, a behavior ending where that
   guard alone is false, and the input it then disables.
2. A driver (`crates/drivers/paxos`) replays only each behavior's inputs, the action and its
   arguments, through the generated `Driver` trait, against the sans-IO implementation in
   `crates/consensus`.
3. After each step the driver observes the implementation's real state; the run goes to
   `spock trace --require-all-fields`.

Action goals (`--cover actions`, a shortest behavior ending in each action) left the
fork's trunk on Dec 8: the eval's addendum (`eval/RULE.md` item 18) found they fail its
detection-delay bar without the hints target. They are on spock branch `exp/actions`, and
the `actions` columns below are measured with them, before Dec 8. The tiers now:

- **goals + probes**: the seek models' coverage goals in the spec, and at every state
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
and arguments, no state, and asks `spock trace` whether the run still matches. If it does
(or matches and then breaks an invariant), the model enables that input there, and the
refusal fails the test; if the run already failed before the probe, that earlier failure is
the verdict. The driver refuses only
what the model's environment requires refuse too (an unsent message), so the correct
implementation passes strict mode with no false alarms. With hidden actions or partial
observations, a match means "enabled in some state the run could be in", which is too weak
a reason to fail; this check is exact only for fully observed runs like these.

The strict tier takes about 10 s. The goals tier runs 9 behaviors (at most 8 steps) and its probes in about 3 s, nearly all
of it in `spock trace` subprocesses.

`crates/drivers/paxos/src/generated.rs` is `spock types --lang rust` output, checked in;
a test fails when it is stale.

The driver contract (`generated::Driver`, mirrored by `harness::Target`): each step returns
`Ok(Applied::Took)`, `Ok(Applied::Refused(reason))` or `Ok(Applied::Unsupported(reason))`,
and `observe` returns `Result<Observation, DriverError>`. A refusal is a verdict on the
implementation; its reason is for people only. An unsupported input skips the witness (or
the probe) and is counted (`harness::unsupported()`), never judged. An `Err(DriverError)` is
the driver's own failure (an unknown acceptor, a server down) and aborts the run with
`RunError::Driver`; it is never read as a refusal. Refusals the driver makes for the
environment it plays (an unsent message, a taken ballot) live in a labelled module
(`network` in Paxos, `environment` in Multi-Paxos), so every other refusal is the
implementation's. `crates/harness/tests/contract.rs` checks the replay loop keeps to this.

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

## Shrinking failing walks

`spock walk` prints a seeded random walk through a model. The walk
tier replays walks against the implementation, with every input probed strictly every few
states, and `harness::shrink` cuts a failing walk down to a short input that shows the same
bug and is still a behavior of the model. Each candidate is first replayed in the model alone
(an inputs-only `spock trace`); only a candidate the model takes goes to the implementation,
and it is kept only if the failure has the same signature (`harness::Signature`): kind,
trigger action, miss kinds and the top-level fields that differ, serialized as fixed JSON.
The miss kinds `not_enabled` and `arguments` count as one, `not_taken`: both say the model
doesn't take that input there, and a shrink that changes arguments can turn one into the
other. Merging them let `delete` shrink Paxos `propose-twice` from 9 to 5 inputs and
Multi-Paxos `prepare-on-equal` from 4 to 3.
Values and line numbers aren't compared. A candidate that fails with another signature isn't
kept as this case, but the first of each other signature is kept as a slipped case: recorded,
and pinned as a bug of its own.

    SPOCK_BIN=../spock/target/release/spock cargo xtask shrink [FLAGS] [PROTOCOL [MUTANT...]]

Flags: `--seeds 1..11`, `--steps 60`, `--max 5` (failing walks shrunk per mutant),
`--probe-every 3`, `--no-strict`, `--variant delete|jump|best` (repeatable or comma-separated),
`--pin`, `--pin-max N`, `--reliability N`, `--reach-max N`, `--model NAME`, `--debug`. An unknown
flag or value is an error. The flags reach the driver's test as one JSON plan in
`$SHRINK_PLAN`, which refuses unknown fields; no other variable configures the shrinker.
`cargo xtask shrink` exits nonzero when a run, shrink or pin fails.

There is one default variant, **`delete`**: delete one input at a time from the back until a
pass deletes none. `jump` (the model jump, below) is opt-in: on Paxos and Multi-Paxos it gave
`delete`'s lengths at about 1.6 times the cost. `best` (`delete`, and `delete` repairing, the
shorter kept, then normalized) is what a case about to be pinned is shrunk with, once per bug.
`ddmin`, the `repair` variant, `best_jump`, `jump_normalize` and the `state` jump goal were
compared below and removed (5/5 plan, Phase 5); the tables keep their results. Records go to
`target/shrink/PROTOCOL/MUTANT.jsonl`, each with the shrunk case as a pinned case and, when
the last pass met one, a passing input one deletion away.

Paxos, walks of `three_ballots` (10 seeds, probes every 3rd state), up to 5 failing walks shrunk
per mutant. Medians; "reference" is the shortest generated witness that catches the mutant
(guard witness plus its probe):

| mutant | walks failing | walk | cut at trigger | `delete` | reference | candidates | `spock trace` calls | seconds |
|---|---|---|---|---|---|---|---|---|
| accept-below-promise | 5 of 10 | 15 | 10 | 7 (7-10) | 7 | 11 | 23 | 0.9 |
| promise-on-equal | 9 of 10 | 14 | 4 | 3 (3-3) | 3 | 4 | 10 | 0.4 |
| promise-omits-vote | 4 of 10 | 16.5 | 10 | 7.5 (7-8) | 9 | 13 | 23.5 | 1.1 |
| ignore-highest-vote | 1 of 10 | 19 | 13 | 9 (9-9) | 9 | 16 | 33 | 1.5 |
| vote-keeps-old-ballot | 10 of 10 | 14 | 7 | 5 (5-6) | 5 | 8 | 15 | 0.7 |
| propose-twice | 7 of 10 | 14 | 7 | 5 (5-9) | 5 | 8 | 15 | 0.5 |
| propose-without-quorum | 6 of 10 | 14 | 4 | 3 (3-9) | 9 | 5 | 11 | 0.4 |
| refusal-with-effect | 7 of 10 | 14 | 10 | 7 (7-7) | 7 | 13 | 20 | 0.8 |
| refuse-skipped-ballot | 10 of 10 | 14 | 3 | 2 (2-2) | none (only every-input probes catch it) | 3 | 3 | 0.1 |

On Paxos, every mutant is caught by some walk, and `delete` lands at or below the reference
length in every case, in about a second and a few dozen `spock trace` calls. Walks cut a probe
failure early, so `truncate` alone does much of the work; `delete` then removes the inputs the
bug doesn't need. `ddmin` reaches the same lengths with up to 3× the candidates, and `repair`
the same lengths with more `spock trace` calls, so neither earns its place on inputs this
short. The cases are identical on a rerun with the same seeds, and the correct implementation
fails none of the walks.

Multi-Paxos, walks of `small`:

| mutant | before (every tier) | walks failing | walk | cut at trigger | `delete` | seconds |
|---|---|---|---|---|---|---|
| refuse-later-notice | missed | 6 of 6 (strict, probes at the first and last state) | 18 | 17 | 11 (11-12) | 1.8 |
| forget-voted-slot | caught by every-input probes | 1 of 20 (probes every state, not strict) | 21 | 8 | 8 | 0.8 |
| peak-lowest-vote | missed | 0 of 20 | | | | |
| lead-known-ballot | missed (the driver can't observe it) | 0 of 20 | | | | |

`refuse-later-notice`, which no generated tier caught, falls to every walk: the second commit
notice a follower gets is refused though the model enables it. The 11-input case is a leader
elected in ballot 2, both slots accepted at s3, and s3's notices for slot 1 and then slot 2; a
passing input one deletion away comes with it. Strict probes over Multi-Paxos's 144 inputs are
the cost: about 30 s a walk.

Inbox poller (`specs/inbox/`), a stand-in for an at-least-once inbox whose task handlers drop
rows they have applied, remembering only a window of recent rows per task. Its window bugs
show only after the window fills and wraps, so their shortest failing inputs are long, and no
generated tier catches them (`cargo xtask mutants inbox`: actions 1 of 5, guards strict under
all probes 1 of 5, both only `ack-whole-batch`). Walks of `small` (40 seeds, probes every
state, strict), 5 failing walks shrunk per mutant; lengths per walk:

| mutant | walks failing | walk (median) | cut at trigger | `delete` | `ddmin` | `repair` | `best` | shortest possible |
|---|---|---|---|---|---|---|---|---|
| window-too-small | 9 of 40 | 26 | 9, 9, 19, 21, 6 | 7, 7, 7, 7, 5 | 7, 5, 5, 5, 5 | 5, 5, 5, 5, 5 | 5, 5, 5, 5, 5 | 5 |
| lookup-skips-last-slot | 33 of 40 | 26 | 10, 11, 21, 9, 9 | 6, 7, 12, 7, 7 | 6, 7, 6, 7, 5 | 6, 7, 12, 5, 5 | 6, 6, 6, 5, 5 | 5 |
| ring-wraps-to-one | 4 of 40 | 24.5 | 19, 21, 11, 15 | 7, 7, 7, 9 | 11, 7, 7, 9 | 7, 7, 7, 9 | 7, 7, 7, 9 | 7 |
| remember-duplicates | 12 of 40 | 25 | 10, 22, 11, 9, 9 | 8, 9, 7, 7, 7 | 6, 7, 7, 7, 6 | 6, 7, 7, 7, 7 | 6, 6, 6, 6, 6 | 6 |
| ack-whole-batch | 40 of 40 | 26 | 2 | 2 | 2 | 2 | 2 | 2 |

`delete`, `ddmin` and `repair` each take 0.3 to 0.9 s and 20 to 65 `spock trace` calls; the
correct inbox fails none of the 40 walks. Here, unlike Paxos, `delete` stops short: `admit(t2)
poll_ok admit(t1) ×3 poll_fails(3) poll_ok` is 1-minimal, since dropping `admit(t2)` or
`poll_ok` alone changes which rows the failing poll serves, but dropping both gives the
5-input case. `ddmin` removes both at once, and `repair` drops the `poll_ok` that dropping
`admit(t2)` disables. Neither wins every walk (`ddmin` keeps 11 where the others find 7).

`best` runs all three, keeps the shortest, then normalizes it (deleting neighbouring pairs,
swapping one input for another, renaming an argument value throughout, each followed by
`delete`), in 2 to 3 s. It is never longer than any of the three, and normalizing makes the
same bug shrink to the same text: every `window-too-small` walk ends at `admit(t1) ×3
poll_fails(3) poll_ok`, whichever task the walk used, and each window bug comes down to one or two texts
(19 cases, 6 texts). The cases it leaves above the shortest (`lookup-skips-last-slot` at 6, one
`ring-wraps-to-one` at 9) need two changes at once.

On Paxos (same 10 seeds as above) `best` finds the same lengths as `delete` except one
`propose-twice` walk (9 to 5), at 2 to 27 s a case instead of about 1 s: normalizing tries
every input of the model at every position. On Multi-Paxos (`refuse-later-notice`, 3 walks)
it keeps `delete`'s 11 to 12 inputs and takes 128 s a case against 2 s, as the model has 144
inputs. So `delete` stays the default, and `best` is for a case about to be pinned, once per
bug, where a shorter and canonical text is worth a couple of minutes.

Circular buffer (`specs/ring/`), after John Hughes's "Testing the hard stuff and staying
sane" as quickcheck-state-machine's `test/CircularBuffer.hs` adapts it: its four bugs have
published shortest counterexamples, so this table has a known answer. The test reads the
buffer after every step, so each shortest case is the published one without its final
`len` call; `shortest_failure` (an ignored test) confirms each by trying every input up to 6
long. Generated tiers: actions 1 of 4, guards strict under all probes 3 of 4 (not
`still-bad-rem`). Walks of `small` (40 seeds, 60 steps, probes every state, strict), 5
failing walks shrunk per mutant; median (min-max):

| mutant | walks failing | cut at trigger | `delete` | `ddmin` | `repair` | `best` | shortest (published) |
|---|---|---|---|---|---|---|---|
| no-size-check | 40 of 40 | 12 (6-16) | 5 (3-7) | 4 (3-5) | 3 (3-4) | 3 (3-3) | 3: `new(1) put put` (4) |
| full-is-empty | 40 of 40 | 3 (2-4) | 3 (2-3) | 3 (2-3) | 3 (2-3) | 2 (2-2) | 2: `new(1) put` (3) |
| bad-rem | 35 of 40 | 17 (4-55) | 6 (4-6) | 6 (4-6) | 4 (4-5) | 4 (4-4) | 4: `new(1) put get put` (5) |
| still-bad-rem | 27 of 40 | 29 (11-55) | 6 (5-6) | 6 (5-6) | 5 (5-6) | 5 (5-5) | 5: `new(2) put get put put` (6) |

`best` reaches the shortest case on all 20 walks, in 0.3 to 1.4 s, with arguments
normalized to the published ones (`put(0)`, the smallest capacity that shows the bug).
`repair` alone gets 11 of 20 there, `delete` and `ddmin` 7 of 20.

### Scored against the shortest case

Three more benchmarks from other libraries' test suites, each with the true shortest failing
input as ground truth (`harness::shrink::shortest`, a breadth-first search, as the
`shortest` column of `cargo xtask shrink`): `circbuf` (quickcheck-state-machine's
CircularBuffer, where the capacity is set once), `memref` (its MemoryReference logic and race
bugs), and `unrelated` (Hypothesis's `UnrelatedCall` stateful test, whose test asserts the
4-step shrunk case). With `ring` and `inbox` above, all with `SHRINK_SEEDS=1..21
SHRINK_PROBE_EVERY=1 SHRINK_MAX=5`, shrunk cases that reach the shortest length:

| benchmark | mutant | shortest | `delete` | `ddmin` | `repair` | `best` |
|---|---|---|---|---|---|---|
| ring | no-size-check | 3 | 2 of 5 | 2 of 5 | 3 of 5 | 5 of 5 |
| ring | full-is-empty | 2 | 2 of 5 | 2 of 5 | 2 of 5 | 5 of 5 |
| ring | bad-rem | 4 | 1 of 5 | 1 of 5 | 3 of 5 | 5 of 5 |
| ring | still-bad-rem | 5 | 2 of 5 | 2 of 5 | 3 of 5 | 5 of 5 |
| circbuf | full-is-empty | 2 | 1 of 5 | 1 of 5 | 1 of 5 | 5 of 5 |
| circbuf | bad-rem | 4 | 0 of 5 | 0 of 5 | 0 of 5 | 3 of 5 |
| circbuf | still-bad-rem | 5 | 3 of 5 | 3 of 5 | 3 of 5 | 5 of 5 |
| memref | logic | 2 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| memref | race | 5 | 3 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| unrelated | check-after-all-three | 4 | 2 of 5 | 2 of 5 | 2 of 5 | 5 of 5 |
| inbox | window-too-small | 5 | 0 of 4 | 3 of 4 | 4 of 4 | 4 of 4 |
| inbox | lookup-skips-last-slot | 5 | 0 of 5 | 1 of 5 | 2 of 5 | 2 of 5 |
| inbox | ring-wraps-to-one | 7 | 2 of 2 | 1 of 2 | 2 of 2 | 2 of 2 |
| inbox | remember-duplicates | 6 | 0 of 5 | 2 of 5 | 1 of 5 | 5 of 5 |
| inbox | ack-whole-batch | 2 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| all | | | 28 of 71 | 35 of 71 | 41 of 71 | 66 of 71 |

`best` takes 0.2 to 4 s a case. Two changes got it there. A failure's signature no longer
tells a probe from a step: a probe the implementation takes to a wrong state and the same
input taken as a step are one bug, and the shortest case is often the step. And normalizing
repairs instead of rejecting: a swap that disables later inputs (`new(2)` to `new(1)`
disables the second `put`) drops them, and a trigger step the model no longer takes hands the
trigger to the input before it. The 5 misses are one input long, and need two changes at
once.

### Jumping to a model state

A walk wanders before it fails, and deleting inputs one at a time can only take out what
the bug doesn't need without changing what's left. The model knows shorter ways to the same
place. `spock reach` (fork branch `claude/project-thread-ty0e40`, off `shrink`) replays a
case's inputs in the model, then searches breadth-first for a shortest behavior to each
place in it, stopping once it has them all:

- `--goal state`: to the state the replay is in there;
- `--goal rest`: to any state the rest of the inputs replays from.

Either way the shortest behavior then the rest of the inputs is a behavior of the model, so
the `jump` variant tries each such prefix, shortest first, as a candidate like any other: it
is kept only if the implementation fails with the same signature. Then `delete`, then jump
again, until neither shortens the case. The goal `state` alone gains almost nothing here:
the consensus and inbox models keep history (message sets, applied rows), so every state a
walk reaches is already at its shortest depth. The goal `rest` asks only for what the rest of
the input needs, and that is where the gain is. Same walks and seeds as the scored table
above, shrunk cases that reach the shortest length:

| benchmark | mutant | shortest | `delete` | `repair` | `jump` (`state` only) | `jump` | `best` | `jump_normalize` | `best_jump` |
|---|---|---|---|---|---|---|---|---|---|
| ring | no-size-check | 3 | 2 of 5 | 3 of 5 | 2 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| ring | full-is-empty | 2 | 2 of 5 | 2 of 5 | 2 of 5 | 2 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| ring | bad-rem | 4 | 1 of 5 | 3 of 5 | 1 of 5 | 4 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| ring | still-bad-rem | 5 | 2 of 5 | 3 of 5 | 2 of 5 | 2 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| circbuf | full-is-empty | 2 | 1 of 5 | 1 of 5 | 1 of 5 | 2 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| circbuf | bad-rem | 4 | 0 of 5 | 0 of 5 | 0 of 5 | 2 of 5 | 3 of 5 | 3 of 5 | 3 of 5 |
| circbuf | still-bad-rem | 5 | 3 of 5 | 3 of 5 | 3 of 5 | 4 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| memref | logic | 2 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| memref | race | 5 | 3 of 5 | 5 of 5 | 3 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| unrelated | check-after-all-three | 4 | 2 of 5 | 2 of 5 | 2 of 5 | 2 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| inbox | window-too-small | 5 | 0 of 4 | 4 of 4 | 1 of 4 | 4 of 4 | 4 of 4 | 4 of 4 | 4 of 4 |
| inbox | lookup-skips-last-slot | 5 | 0 of 5 | 2 of 5 | 0 of 5 | 2 of 5 | 2 of 5 | 2 of 5 | 2 of 5 |
| inbox | ring-wraps-to-one | 7 | 2 of 2 | 2 of 2 | 2 of 2 | 1 of 2 | 2 of 2 | 1 of 2 | 2 of 2 |
| inbox | remember-duplicates | 6 | 0 of 5 | 1 of 5 | 0 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| inbox | ack-whole-batch | 2 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 | 5 of 5 |
| all | | | 28 of 71 | 41 of 71 | 29 of 71 | **50 of 71** | 66 of 71 | 65 of 71 | 66 of 71 |
| median candidates | | | 5 | 5 | 5 | 5 | 64 | 43 | 69 |
| median seconds | | | 0.10 | 0.13 | 0.10 | 0.14 | 1.38 | 1.01 | 1.50 |

`jump` reaches the shortest case nearly twice as often as `delete` for the same number of
candidates, and beats `repair` too; on inbox it finds `window-too-small`'s 5 inputs in 4
candidates where `delete` stops at 7. It doesn't add to `best` (66 either way: what `best`
misses needs two changes at once, and a jump keeps the rest of the input as it is), and
`jump_normalize` gets 65 of 71 with two thirds of `best`'s candidates. Taking the
shortest jump first can lose: one `ring-wraps-to-one` walk ends at 9 where `delete` finds 7.

On Paxos (12 mutants, `SHRINK_SEEDS=1..11 SHRINK_PROBE_EVERY=3`) `jump` gives `delete`'s
length on every mutant, at 0.4 to 2.7 s a case against 0.1 to 1.3 s: cut at the trigger, the
cases are at most 13 inputs and `delete` already reaches the guard witnesses' lengths. On
Multi-Paxos `refuse-later-notice` (3 walks, 17 inputs at the trigger) both end at 11 to 12;
`jump` tries 15 candidates to `delete`'s 23, and its `spock reach` searches (about a second
each on `small`) make it 3.1 s against 1.9 s.

`peak-lowest-vote` stays out of reach: no walk fails, so there is nothing to shrink. Walks of
`three_ballots` (`SHRINK_MODEL=three_ballots`, 1,000 seeds, no probes) quiesce after 15 to
26 steps, and none takes a leader through votes for one slot in two ballots. That is a gap in
what walks generate, which the writes tier at three ballots already fills (12 steps).

    cargo xtask shrink --variant delete,jump --reach-max 500000 inbox

`--reach-max` caps each search's distinct states (`spock reach` exits 17 then), and places it
didn't reach are skipped. Only the `rest` goal is left.

### Pinned shrunk cases

A shrunk case worth keeping is written as three files, in a folder per failure signature
(`harness::pin`):

    PINS/<kind>.<action>.<signature hash>/<case hash>.json       the failing inputs
    PINS/<kind>.<action>.<signature hash>/<case hash>.pass.json  the nearest passing input
    PINS/<kind>.<action>.<signature hash>/<case hash>.read.json  what tells them apart

The case and its passing input are bare `[{action, args}]` arrays, the format `spock check
--pin` writes, so one replay reads both; when the read says `probe`, the last input is tried
as a probe after the others. The read holds the signature, the values that differed
(`spock trace`'s `path`, `seen` and `spec`), where the case came from (spec, model, seed, walk
settings), the edit from the case to its passing input, and how many of 3 fresh replays
reproduced the case's failure and the passing input's pass. A pin is written only if all of
them do. The case hash is of the case file's bytes, so shrinking to the same case again names
the same files. Nothing is overwritten: an identical file is left as it is, and a different
passing input or read for a case already pinned is reported and kept, so a different shrink
of a bug arrives as a new file for review.

Each bug is pinned once, from the first walk that shows its signature, shrunk with `best`:
the default variant stays cheap, and `best`'s extra minutes go to the case being kept.
The passing input is one edit from the case: one input deleted or replaced. The last
shrinking pass usually meets one; if not, each single deletion and then each single
replacement over `Action::all()` is tried. Only if none passes does the pin keep the closest
passing input `repair` met, which can drop several inputs (deleting one disabled the trigger),
and its read says `"one_edit": false`. A case with no passing input at all is pinned without one.

    SPOCK_BIN=... cargo xtask shrink --pin inbox            # pins under target/shrink/inbox/pins/MUTANT/
    SPOCK_BIN=... cargo xtask golden write|check|shortest [PROTOCOL [MUTANT...]]

Pins of real bugs go in each driver's `pins/` folder, committed with the fix: `cargo xtask pin
PROTOCOL` walks the implementation as it is and pins each bug it finds there, and
`pinned_cases_pass` (in `cargo test`) replays them, so the bug can't come back unnoticed. The
folders are empty: no testbed has a real bug yet.

Mutant pins are evaluation output, except one **golden pin** per mutant under
`crates/xtask/golden/PROTOCOL/MUTANT/`, which tests the shrinker. `cargo xtask golden check`
seeds each mutant and checks that its pin still fails with the signature its read records,
that its passing input passes (`pinned_cases_show_their_bug`), that shrinking the same
walk again writes the same files byte for byte, and that the default variant shrinks that
walk to the length and signature `crates/xtask/golden/PROTOCOL/lengths.json` records. A
shrunk length below the ground truth in `crates/xtask/golden/shortest.json` (the shortest
failing input, by breadth-first search; `cargo xtask golden shortest` refreshes it where a
driver has `shortest_failing`) fails too. Without mutants the golden pins are regression
cases: `golden_pins_pass` (in `cargo test`) replays every one and its passing input on the
correct implementation and checks the model still takes their inputs.

Golden pins written by `cargo xtask golden write` (walks of each testbed's walk model, 60 steps;
Paxos probes every 3rd state, Multi-Paxos only the first and last, the rest every state). Each
pin is the first failing walk in the protocol's seed range. `delete` is the default shrinker's
length (what `lengths.json` records and CI checks); the pinned case is `best`'s. Lengths count
the trigger; the passing input is the edit from the case:

| testbed | mutant | seed | walk | delete | pinned (`best`) | failure | passing input |
|---|---|---|---|---|---|---|---|
| circbuf | bad-rem | 1 | 60 | 4 | 4 | diverged (step) | replace #1 with `new(2)` |
| circbuf | full-is-empty | 1 | 60 | 2 | 2 | diverged (step) | replace #1 with `new(2)` |
| circbuf | still-bad-rem | 5 | 60 | 8 | 5 | diverged (step) | delete #3 |
| inbox | ack-whole-batch | 1 | 25 | 2 | 2 | diverged (step) | none |
| inbox | lookup-skips-last-slot | 1 | 25 | 6 | 6 | diverged (step) | delete #5 |
| inbox | remember-duplicates | 2 | 25 | 9 | 6 | diverged (step) | delete #5 |
| inbox | ring-wraps-to-one | 55 | 26 | 7 | 7 | diverged (step) | delete #6 |
| inbox | window-too-small | 17 | 27 | 5 | 5 | diverged (step) | delete #4 |
| memref | logic | 1 | 60 | 2 | 2 | diverged (step) | none |
| memref | race | 1 | 60 | 5 | 5 | diverged (step) | delete #4 |
| multipaxos | ack-new-value | 1 | 19 | 6 | 6 | diverged (step) | delete #5, #6 |
| multipaxos | prepare-on-equal | 1 | 19 | 3 | 2 | took disabled (probe) | delete #1 |
| multipaxos | propose-duplicate | 1 | 19 | 6 | 6 | refused enabled (step) | delete #5, #6 |
| multipaxos | refuse-later-notice | 1 | 19 | 11 | 11 | refused enabled (step) | delete #11 |
| paxos | accept-below-promise | 3 | 21 | 7 | 7 | took disabled (probe) | delete #6 |
| paxos | ignore-highest-vote | 7 | 20 | 9 | 9 | took disabled (probe) | delete #8 |
| paxos | promise-omits-vote | 3 | 21 | 7 | 7 | diverged (step) | delete #6 |
| paxos | promise-on-equal | 1 | 13 | 3 | 3 | took disabled (probe) | delete #3 |
| paxos | propose-twice | 1 | 13 | 5 | 5 | took disabled (probe) | delete #5 |
| paxos | propose-without-quorum | 1 | 13 | 3 | 3 | took disabled (probe) | delete #2 |
| paxos | refusal-with-effect | 1 | 13 | 7 | 7 | refusal changed state (probe) | delete #6 |
| paxos | refuse-skipped-ballot | 1 | 13 | 2 | 2 | refused enabled (step) | none |
| paxos | vote-keeps-old-ballot | 1 | 13 | 5 | 5 | diverged (step) | delete #4, #5 |
| paxos | vote-keeps-old-value | 36 | 14 | 10 | 10 | diverged (step) | delete #9 |
| paxos | vote-skips-promise | 1 | 13 | 5 | 5 | diverged (step) | delete #4, #5 |
| ring | bad-rem | 1 | 60 | 4 | 4 | diverged (step) | replace #3 with `new(1)` |
| ring | full-is-empty | 1 | 60 | 2 | 2 | diverged (step) | replace #1 with `new(2)` |
| ring | no-size-check | 1 | 60 | 3 | 3 | took disabled (probe) | delete #3 |
| ring | still-bad-rem | 1 | 60 | 5 | 5 | diverged (step) | delete #3 |
| unrelated | check-after-all-three | 1 | 5 | 4 | 4 | refused enabled (step) | delete #3 |

All 30 golden pins pass `cargo xtask golden check`: each fails under its mutant with the
signature its read records, its passing input passes, shrinking the same walk again wrote the
same bytes, and `delete` reached the length `lengths.json` records. 23 of 30 come with a passing
input one edit away: 19 one deletion (usually the input just before the trigger) and 4 one
replacement (`new(2)` for `new(1)`). In 4 no single deletion or replacement passes, and the pin
keeps `repair`'s neighbour (`"one_edit": false`). Three cases two inputs long have no passing
input. `delete` matches `best` on 27 of 30; `best` is shorter on circbuf `still-bad-rem` (8 to 5),
inbox `remember-duplicates` (9 to 6) and Multi-Paxos `prepare-on-equal` (3 to 2). Paxos
`lowest-vote-wins` has no failing walk (no state of these models tells highest from lowest, as
above), nor do 8 of Multi-Paxos's 12 mutants in seeds 1 to 3.

Walks choose an action uniformly, then its arguments (`spock walk`), so the first failing seed
moved for two mutants when that changed: inbox `ring-wraps-to-one` (seed 11 to 55) and Paxos
`vote-keeps-old-value` (9 to 36).

**Two bugs in one implementation.** With two of a testbed's mutants applied at once
(`cargo xtask shrink ring no-size-check+bad-rem`), 20 walks a pair, ring and inbox: the
signature tells the two bugs apart in 9 of 15 pairs, every pair with ring `no-size-check` (a
`put` the model refuses) or inbox `ack-whole-batch` (a wrong `cursor`). In the other 6 both bugs
show the same symptom: ring `full-is-empty`, `bad-rem` and `still-bad-rem` all diverge at `put`
on `items` (`bad-rem` and `full-is-empty` with the same values), and inbox
`window-too-small`, `lookup-skips-last-slot` and `remember-duplicates` all diverge at `poll_ok`
on `applied`. A signature is a symptom class, not a bug: no signature built from observations
separates those. Shrinking under one signature can reach the other bug (`no-size-check+bad-rem`
slips); the run keeps the first such case and pins it too, with `found.slipped_from`.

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
`Action.all()`), and Vitest tests that replay `--cover guards` behaviors and check
the observed runs with `vitest-spock`'s `checkTrace`. Its mutants score as the Rust ones do:

| tier | caught |
|---|---|
| action witnesses | 1 of 9 |
| guard witnesses, strict | 8 of 9 |
| + every input of `Action.all()` probed | 9 of 9 |

    cd ts && bun install
    SPOCK_BIN=../../spock/target/release/spock npx vitest run
    SPOCK_BIN=../../spock/target/release/spock npm run mutants

## Evidence program (`cargo xtask eval`)

Which generated-test families earn their place, measured on mutants nobody chose: the rule
is pre-registered in [`eval/RULE.md`](eval/RULE.md), pooled over nine fast targets (ring,
circbuf, unrelated, memref, alternating bit, two-phase commit, Paxos, inbox, KV store), with
Multi-Paxos and Raft (joshvera/raft-vote-testbed) as a confirmation tier; cargo-mutants'
mutants are frozen in `eval/mutants/`. The default tier
is 10 seeds of random walks with strict probes; each family is charged its generation and
replay time as extra default walks. Mutants are applied in scratch copies under
`target/eval/`, never in this tree. Long runs go to the `Eval` workflow
(`.github/workflows/eval.yml`); `cargo xtask eval report` writes `eval/report.md`.

    cargo xtask eval freeze TARGET [--raft-root ../raft-vote-testbed]
    cargo xtask eval measure TARGET              # clean run: freezes witnesses, times tiers
    cargo xtask eval run TARGET [--set seeded] [--shard K/N] [--mutant ID]... [--resume]
    cargo xtask eval report

## Running

Needs a `spock` built from the `test-generation` branch of
[joshvera/spock](https://github.com/joshvera/spock) (`--cover guards|writes`,
`types --lang rust`, `walk`, `reach` and `types --driver`), on the `PATH` or as
`$SPOCK_BIN`. Reports are cached in the system's temporary directory by binary, arguments,
and the text of every `.spock` file in the spec's folder.

    SPOCK_BIN=../spock/target/release/spock cargo test
    SPOCK_BIN=../spock/target/release/spock ci/gate.sh   # the quick check before a merge (MERGING.md)
    SPOCK_BIN=../spock/target/release/spock cargo xtask mutants [paxos|multipaxos|inbox [MUTANT...]]

## Layout

- `specs/paxos/`: the Paxos spec, with message delivery lifted into action parameters so a
  test can name which message is delivered (same state graph as Spock's `specs/paxos.spock`).
- `crates/consensus`: sans-IO protocols.
- `crates/harness`: runs the checker, records observed runs, checks them.
- `crates/drivers/paxos`: the Paxos driver and its replay tests.
- `specs/multipaxos/`, `crates/drivers/multipaxos`: the same for Multi-Paxos.
- `specs/inbox/`, `crates/drivers/inbox`: the inbox poller (`consensus::inbox`).
- `specs/ring/`, `crates/drivers/ring`: the circular buffer (`consensus::ring`).
- `specs/lossy/`, `crates/drivers/lossy`, `crates/consensus/src/lossy.rs`: Paxos over a
  lossy network, and the refusals testbed (`harness::refusals`, `tests/refusals.rs`).
- `crates/xtask`: `cargo xtask mutants`, `shrink`, `golden`, `pin`, `refusals` and `eval`;
  `crates/xtask/golden/`: one pinned shrunk case per mutant.
- `crates/drivers/*/pins/`: pinned shrunk cases of real bugs (none yet).
- `eval/`: the evidence program's rule, frozen mutant sets, and its runs.
- `ts/`: the Paxos port, its generated TypeScript driver, and Vitest replay tests.
