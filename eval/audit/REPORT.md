# Driver observability: do walks miss bugs because drivers don't look?

Draft for review (thread "Make drivers observe more state", Dec 7 2026). Purpose: decide
whether "state the driver never compares" explains the mutants Spock's default walks run but
don't kill, and if so, what general mechanism fixes it. Scope: the testbed's raft-rs, Paxos
and kvs targets; the default tier (D: seeded random walks, strict, every input probed in
every state). Implemented behaviour is marked **built**; proposals are marked as such.

Versions. raft-rs: tikv/raft-rs 975ce71 as vendored (#511/#597 fixes). Spock for the audit:
joshvera/spock `test-generation` 7ee33c3; the eval run it is joined with used a058ad7 plus
`eval/raftrs/spock-walk-weight.patch` (run 47737508501), whose walks Fable checked equal
7ee33c3's. Testbed: conformance-testbed branch `claude/project-thread-hr01n6`. Spock codegen
prototype: branch `claude/driver-views` 502d3a3. No generic checker, TLC or Apalache is
involved. All text and code here is Claude-written; Josh has not reviewed it.

## Answer

Mostly no. On raft-rs (model `wide`, weighted 60-step walks, D kills 233 of 451 counted
mutants), the infection audit below sorts all 218 counted mutants D does not kill:

| what the mutant does on D's own walks | mutants |
|---|---|
| never changes any implementation state (not infected) | 208 |
| changes only state the observation doesn't show (hidden) | 7 |
| changes the observation, and the model accepts it | **0** |
| driver error: the driver can't map the state (D says unknown, not a kill) | 3 |
| check: D kills that change the observation / crash | 179 / 54 of 233 |

So unobserved infection is 7 of D's 215 passes (3%). The model never accepted a wrong
observation: every observed difference was a kill, and no D kill audited clean. The dominant
cause, by a factor of 30, is that the mutated code never runs with values where it matters:
158 of the 208 sit in functions the small model's walks never reach (snapshots, read index,
group commit, `load_state`, batching, flow control). That is reach and model width, not
observation.

On Paxos and kvs there is no hidden infection at all: the audit's `observed` set equals D's
kill set exactly (29 of 29, 28 of 28), and Paxos's three survivors never infect (the quorum
mutants equivalent at three acceptors, as 3b triaged).

Of the 7 hidden ones, 5 have one shape: the implementation keeps a model field in a second
place the driver doesn't read. A **view** (built) reads that copy and requires it to equal
the observation; views catch all 5 with no model change and no false alarm. The other two
change state with no model meaning (196, a follower's own progress; 326, inflight-window
bookkeeping).

The other options proposed for this thread find little to fix on these targets:

- "Let the spec name what must be observed": mostly exists. The harness runs
  `spock trace --require-all-fields`, and all 14 testbed drivers observe every field. Two
  gaps: the flag checks top-level fields only, and in session mode it is checked once at
  finish rather than per line.
- "Flag model state no driver field reads": nothing to flag statically here. The audit is
  the dynamic version of this check (it finds state that differs and isn't read); a
  mutant-free version (perturb one implementation field, see if the observation moves) was
  not tried. It may pay for agent-written drivers (Spockular), unmeasured.
- "A driver-side state digest compared with the model": a digest can only cover modelled
  state, which the observation already covers. The audit's digest works only against a
  clean run, which a real test doesn't have.

## The framing: reach, infect, propagate, reveal

Mutation analysis splits a surviving mutant by the RIPR model (Li and Offutt, *Test Oracle
Strategies for Model-Based Testing*, TSE 2017): a test must **reach** the change, the change
must **infect** state, the infection must **propagate** to something observed, and the
oracle must **reveal** it. Coverage (Gap 4, `eval/raftrs/COVERAGE.md`) measured reach. This
thread measures the other three for walks:

- infect = some implementation state differs from the clean run's at the same event;
- propagate = the driver's observation (or the step's `Applied`) differs;
- reveal = `spock trace` (strict) rejects it, i.e. D kills.

The closest prior tool is RENERI (Vera-Pérez, Danglot, Monperrus, Baudry,
[arXiv:1909.04770](https://arxiv.org/pdf/1909.04770)): for Java methods whose body removal
no test detects ("pseudo-tested", Niedermayr et al.), it compares program state at the
method boundary and in test code between the original and the changed run, and classes each
survivor as no-infection (37%), no-propagation (37%) or weak oracle (27%). The audit is the
same experiment for model-driven walks, with the whole implementation state as "boundary"
and the model as oracle. The contrast is the result: hand-written unit tests lose a quarter
of their survivors to weak assertions and a third to state they never look at; Spock's
oracle (the whole observed state, judged against the model at every step and probe) loses
none to weakness and 3% to unobserved state. Related measures: checked coverage (Schuler and
Zeller, [ICST 2011](https://www.st.cs.uni-saarland.de/publications/files/schuler-icst-2011.pdf)),
statements a dynamic slice from the assertions reaches; observable MC/DC (Whalen et al.,
[ICSE 2013](https://orbilu.uni.lu/bitstream/10993/10970/1/13omcdc.pdf)), a condition counts
only if its effect propagates to an output. TLA+ trace validation (Cirstea, Kuppe, Loillier,
Merz, Rousset, [arXiv:2404.16075](https://arxiv.org/abs/2404.16075)) allows partial logging
and warns that "too imprecise logs may even lead to erroneous traces being [accepted]"; the
Spock harness sits at the other extreme (every field, `--require-all-fields`), which is why
the weak-oracle column is empty.

## Method: the infection audit (built)

`harness::audit` (testbed) runs D's walks twice, on the clean code (`record`) and on a
mutant (`compare`), with no `spock trace` at all:

- **Same inputs.** `record` asks `spock walk` for each seed's walks (10 seeds x 10 walks,
  60 steps, `SPOCK_WALK_ARGS` weights, the eval's `walk_seed`) and saves them; `compare`
  replays the saved inputs. Each state is probed with every input on a clone, with the
  eval's per-seed seen set, exactly as `harness::replay_probing` does. An event is a walk
  state or a probe.
- **Two digests per event.** The observation (the JSON `spock trace` reads) and the
  internals: everything the implementation holds, through a new `Internals` trait the
  driver implements. Each is flattened to leaves and hashed per group
  (`node.n1.log`, `nodes.N1.raft/raft_log/applied`), FNV-1a, so a run is ~350 MB on raft-rs
  and compared by streaming.
- **Classes.** `observed` (observation or `Applied` differs somewhere), `hidden` (only
  internals differ), `clean` (nothing differs), `diverged` (events differ only in which
  ones exist), `crashed` (a panic).
- **Checks.** Clean against clean: 128,089 events, no difference (raft-rs internals exclude
  nothing: raft-rs draws its election timeout from a fixed range [3, 4) here). The audit's
  `observed` set equals D's kills on Paxos and kvs, and on raft-rs every D kill is `observed`
  or `crashed`. The audit builds release with `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true`:
  without it four `+`→`-` mutants that panic in the eval's dev build wrap silently and read
  clean.

raft-rs's internals are every `RaftCore` field and `RawNode`'s (an `audit_fields` method in
a separate module declared near the top of `raft.rs`; all 501 frozen mutant patches still
apply, checked by dry run), `MemStorage`'s hard state, conf
state and entries, every message in the network with all protobuf fields, and the entries
the application was handed. Paxos: acceptors, proposer, network (`Debug`). kvs: the store.

Runs: raft-rs on GitHub Actions (`.github/workflows/raftrs-audit.yml`, final run
47746978930, 20 shards, all 451 counted mutants; ~47 s per mutant including the build), Paxos
and kvs locally (2 min each). Joined with D's verdicts and the coverage thread's reach data
by `eval/raftrs/audit_report.py --coverage`. Data: `eval/audit/{raftrs,paxos,kvs}`
(`raftrs/REPORT.txt` is the full table, including per-function counts).

## Results

### raft-rs, model `wide`, weighted walks (this thread)

D's verdicts are run 47737508501 scored with `eval/raftrs/score.py` (note: each shard's log
archive also carries the committed small-model results, so only files that differ from
761087d's copy are D's; extracting them naively gives 159 kills instead of 233).

Counted D passes (215) by A (raft-rs's own tests plus trace validation) and by reach. Reach
is the small model's walks (Gap 4 data, `eval/raftrs/coverage.json`); wide reaches somewhat
more, so "unreached" here is an upper bound for wide.

| | A kills | A misses |
|---|---|---|
| not infected, unreached by the small model's walks | 131 | 27 |
| not infected, reached | 26 | 24 |
| hidden | 5 | 2 |
| observed and accepted by the model | 0 | 0 |

Where the 208 not-infected ones sit (top functions; full list in `REPORT.txt`). Unreached
(158): `step_leader` 15, `restore` 13, `load_state` 8, group commit (`check_group_commit_consistent`,
`enable_group_commit`, `assign_commit_groups`, ...) 19, `try_batching` 7, read index
(`handle_ready_read_index`, `pending_read_count`, ...) 17, snapshots 13, inflight buffers 7.
Reached (50): `maybe_commit_by_vote` 8, `campaign` 5, `handle_append_response` 4,
`post_conf_change` 4, `send` 3, `step` 3, `handle_heartbeat_response` 3, logging functions 3.
The reached group is where equivalence triage or goals inside functions apply; the unreached
group is model width.

Driver errors (D unknown, not counted as kills by the current rule): 094 and 122 (`send` and
`prepare_send_entries`; the audit sees the events themselves differ) and 418 (`step_follower`,
observed). Thread "Do driver errors count as kills" owns whether "the driver can't map the
implementation's state" should count; Josh has not decided. If it counts, D gains 3.

The hidden seven:

| mutant | what changes | where the model's value has a second copy | caught by |
|---|---|---|---|
| raftrs-049 `hard_state -> Default` | persisted hard state blank | `MemStorage` hard state (term, vote, commit) | `storage` view |
| raftrs-173 `commit_apply -> ()` | applied index stuck | `raft_log.applied` = commit after a synchronous pump | `applied` view |
| raftrs-174 `commit_apply_internal -> ()` | same | same | `applied` view |
| raftrs-114 `send` `>`→`==` | vote requests lose `deprecated_priority` | the message's legacy priority field | `wire` view |
| raftrs-115 `send` `>`→`<` | same | same | `wire` view |
| raftrs-196 `on_persist_entries` `&&`→`\|\|` | a follower's own `Progress` | none: overwritten when it becomes leader | none |
| raftrs-326 `handle_heartbeat_response` `&&`→`\|\|` | an inflight slot freed while not full | none: flow control is not in the model | (model width) |

raft-rs's own tests miss 114 and 115: the views kill two mutants nothing else in this
project kills.

### raft-rs, model `small`, uniform walks (thread "Measure raft-rs line coverage under walks")

That thread's independent state diff (`eval/raftrs/INFECTION.md`, branch
`claude/project-thread-txywa4` acb5e01) on the 53 mutants raft-rs's tests kill and D's
walks reach: 43 not infected, 3 driver errors, 7 unobserved (002 uncommitted size; 049; 173;
174; 187 the leader's own progress; 196 a follower's own progress; 238 a pre-vote message's
`context`). Model `wide` observes the uncommitted size, so 002 is killed there, as are 187
and 238 (they propagate to observed state on wide's walks). 196 changes a follower's own
`Progress`, which raft-rs overwrites when the node becomes leader: no model meaning, and no
view catches it.

### Paxos and kvs

| target | mutants (compiling) | observed | hidden | clean | D kills |
|---|---|---|---|---|---|
| Paxos (`three_ballots`) | 32 | 29 | 0 | 3 (019, 020, 034) | 29 |
| kvs (`small`) | 28 | 28 | 0 | 0 | 28 |

Both drivers read the implementation's single copy of every model field, and the
implementations keep no state outside the model except the Paxos proposer's ballot set,
which no surviving mutant touches.

## Views (built)

A view is a second reading of some model fields from another place the implementation keeps
them. The harness requires each view to equal the observation at every state it checks; the
observation alone is still what `spock trace` judges, so a view needs no spec change and
cannot make the model accept anything it rejected.

- **Testbed.** `harness::views::View { name, fields: Vec<(path, value)> }`, paths in the
  flattened observation (`node.n1.term`, `node.n1.log[3]`, `net[2].priority`; map entries by
  key). `Target::views()` defaults to none. `replay_probing` checks views after each step and
  each probe that took, before the trace check, and fails with the new
  `Kind::ViewDisagrees` (its own signature kind, so shrinking keeps it apart).
- **Spock** (branch `claude/driver-views`): `spock types --lang rust` emits `View` and a
  default `Driver::views`. TypeScript is not done. Not exercised end to end: the testbed uses
  its own `Target::views`, and merging the codegen change needs the 14 testbed drivers'
  `generated.rs` regenerated in the same change (their `generated_code_is_current` tests fail
  otherwise, which is why the fork's `ci/gate.sh` fails on the branch).
- **raft-rs** (`RaftRs::views`): `storage` (hard state term/vote/commit, entries' terms),
  `applied` (`raft_log.applied` and the application's entries as the commit index and log
  prefix), `progress` (a leader's own `matched` = its log length), `wire` (a vote request's
  `deprecated_priority` repeats a positive priority; `context` is empty or
  `CampaignTransfer`, which is `transfer`). ~90 lines.

Evidence:

- **False alarms:** none. 128,089 clean audit events, and 100 of 100 judged clean walks
  with `RAFTRS_VIEWS=1` (the eval hook checks views only with that flag, so the
  pre-registered rule runs unchanged).
- **Kills:** 049, 114, 115, 173, 174 on wide (5 of 451 counted, +2.1% over D's 233), each
  failing the judged eval with `view_disagrees` on 10 of 10 seeds.
- **In-sample.** The views were written after seeing which mutants hide. Their zero false
  alarms is out-of-sample (clean runs); their kill count is not. Treat +5 as an upper bound
  until a target whose views are written before its mutants are run.
- **Cost:** no extra `spock` work; one equality per state per view. Not timed.
- **Preconditions.** raft-rs's views encode this driver's synchronous pump: storage is
  persisted and entries applied inside the same step, with no compaction, snapshots or read
  index. A driver that persists or applies asynchronously needs views that allow lag
  (`applied <= commit`), which the equality form can't say. The doc comment on
  `RaftRs::views` states these.

What a view stands in for. Each of the five is a behaviour the model doesn't take: a
restart (049 is caught by any model with a crash-recovery action that reloads storage), an
application consuming entries (173/174), a mixed-version peer reading the legacy field
(114/115). Widening the model to those actions is the principled fix; a view is the cheap
substitute that checks the same equality in every state instead of only after the action.

## Options compared

| option | status | evidence here | verdict |
|---|---|---|---|
| infection audit (classify survivors: not infected / hidden / accepted) | built (testbed) | sorted all 218 raft-rs non-kills; Paxos/kvs exact | keep as a diagnostic; it says which lever a survivor needs |
| views (second copies must agree) | built (testbed + spock branch) | +5 raft-rs kills (in-sample), 2 nothing else kills; 0 false alarms | keep, experimental and opt-in |
| count driver errors as kills | scoring rule, not built | +3 on raft-rs | Josh's call (thread "Do driver errors count as kills") |
| spec names what must be observed | exists (`--require-all-fields`) | all drivers observe every top-level field | per-line in session mode, nested fields: small follow-ups |
| flag model state no driver reads | not built | nothing to flag on 14 drivers | only for agent-written drivers, if measured there |
| driver digest vs model | not built | covers only modelled state, already observed | drop |
| widen the model (restart, apply, flow control, group commit, read index) | thread "Guide model widening from code coverage" | 158 unreached + 326 | the main lever, owned there |

## Recommendation

1. No RFD. The evidence doesn't support a language or contract change: the oracle is not
   the bottleneck, and views are a driver-side convenience with no model semantics.
2. Merge the audit and views into the testbed as experimental and opt-in (the frozen eval
   runs unchanged; views only with `RAFTRS_VIEWS=1`). Hold the fork's codegen hook until a
   second target wants views and the 14 drivers are regenerated with it.
3. Route the survivors: the 158 unreached to the model-width thread, the 50 reached but
   uninfected to equivalence triage and the goals-inside-functions thread; the audit's
   `clean` list is their input.
4. Run the audit on any new target before blaming walks or the oracle; it costs one clean
   recording plus one build per mutant.

## Caveats

- One real target. Paxos and kvs are small, single-copy implementations; their zero is
  expected, not a second data point for views.
- "Not infected" means not on these 100 walks; longer, differently weighted or wider-model
  walks could infect.
- The audit's seen set is keyed on the observation, as the eval's is. A mutant that changes
  only hidden state can make the audit probe a different set of states than the clean run;
  the streaming compare reports that as `diverged`/unmatched, not as clean.
- Internals are hashed from `Debug` output; a `Debug` whose order isn't deterministic (for
  example `read_only`'s queue) would show as hidden. The clean-vs-clean run found none.
- The audit counts a step or probe whose `Applied` differs as observed even if the
  observation is the same; every such case here was a D kill.
- Fable's adversarial review graded the first draft 3/5; this revision addresses its
  findings (counts, driver errors, in-sample views, preconditions, per-function breakdown,
  reach source, threats). Not re-reviewed.
