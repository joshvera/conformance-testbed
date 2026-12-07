# bank-driver: F0004's edge-soundness experiment (drafted as RFD0019)

A bank store with a lock per account (`src/store.rs`), driven by `k` lanes at once with the
lane clocks, stutter-only barrier and barrier probes of spock's F0004 (`src/lib.rs`), against
`specs/bank/bank.spock`'s `two_accounts`. Each operation takes a ticket from one global
counter while it holds its locks: the true order, which only the experiment reads.

    cargo build --release -p bank-driver
    spock check specs/bank/bank.spock --model two_accounts --cover guards --cases /tmp/bank-cases
    SPOCK_BIN=path/to/spock target/release/rfd0019 /tmp/bank-cases /tmp/bank-out 100

`spock` must be built from F0004's prototype branch (`claude/rfd0019-prototype`):
stutter-only lines, `--strict` under `--log`, `spock types --lanes`. `generated.rs` is
`spock types ... --lang rust --lanes`.

## What it runs

- **Workloads.** `walks_probed` is F0004's mode: 12 random inputs split evenly over the
  lanes, then, after the barrier, every input of the model (`Action::all()`) given once,
  alone, in a seeded shuffled order. A refused probe is a refused line judged by `--strict`;
  a taken one is a step. `random` is the same walks without the probes. `cases` is the 7
  generated guard and action cases (`--cover guards`), dealt to lanes round-robin after a
  seeded shuffle, all on one store from one `init`, each case's last input after the
  barrier; F0004 drops it for guard cases at `k = 1`, and it stays here as the evidence.
- **k.** `1 fresh` runs each case alone on a fresh store through the lane code; `1 shared` is one
  lane giving every case on one store; then 2 and 4.
- **Store bugs.** `lost_update`, `overdraft`, `torn_transfer`, `leaked_hold` (see
  `store.rs`). `leaked_hold` reserves and releases a transfer's amount in a `pending`
  counter without the lock, and the guard reads `bal - pending`; a lost reserve or release
  mostly changes which inputs are refused, and can drive the counter negative and let a
  transfer overdraw. "Bug showed" counts runs where the
  bug did something a correct store couldn't (for `leaked_hold`, a swap that lost a write or
  a nonzero `pending` at the end).
- **Driver bugs.** `late_clock` reads the clock after the step returns; `early_count` raises
  the lane's own count before the step returns; `ack_before_apply` hands deposits to an
  applier thread that applies them 2 ms later and returns `Took` at once, showing nothing.
  `applier_waits` is its control: the same applier, with the step waiting for it.
- **Held schedules** (`k = 2`, correct store): lane 1 deposits 2 into A and lane 2 audits.
  `held_return`: lane 2 waits until lane 1's count says it returned; lane 1's deposit
  reaches the store only once lane 2's audit took effect. `held_apply`: lane 2 waits until the
  deposit took effect; lane 1 returns only once lane 2 has returned. Each hold waits for
  lane 2's count or the store, up to 20 ms, since a driver that keeps the rules can never
  satisfy some of them.
- **`1 replay`** is RFD0016's replay proper: each case alone, one trace, the full state
  observed after every input, `--strict --require-all-fields`.
- **Delays.** Each operation holds its locks 0-300 µs and returns 0-300 µs after letting
  go; a bug's window is 300 µs. Seeds fix dealing, delays and probe order, not the OS
  schedule, so a rerun's counts differ by a few runs.

## Results (100 seeds, `results/`)

`results.md` has the aggregates; `runs.csv.gz` one row per lane run (exit, failure kind,
edges, wrong edges, whether the bug showed, unmet holds), written from the output directory
by `scripts/runs_csv.py`, which defines the failure kinds. Replays aren't in it.

- **Edges are true by construction for a driver that keeps the contract.** Every ticket is
  taken before its step returns. The 14,996 edges from the two contract-keeping drivers
  (`none`, `applier_waits`), 0 wrong, check the lane code; the held schedules check that a
  broken rule is seen.
- **Correct runs pass.** 0 of 1,600 runs at `k > 1` with a correct store and a
  contract-keeping driver failed; no buggy-store run failed unless its bug showed.
- **Seeded bugs need `k > 1`.** None showed at `k = 1`. Caught out of runs where the bug
  showed:

  | store bug | cases k=2 | cases k=4 | walks k=2 | walks k=4 | walks + probes k=2 | walks + probes k=4 |
  |---|---|---|---|---|---|---|
  | lost_update | 97/97 | 100/100 | 57/57 | 70/70 | 58/58 | 70/70 |
  | overdraft | 0/0 | 0/0 | 14/14 | 28/28 | 10/10 | 30/30 |
  | torn_transfer | 0/0 | 0/0 | 22/61 | 33/67 | 21/60 | 31/67 |
  | leaked_hold | 0/0 | 0/0 | 0/44 | 1/78 | 5/43 | 9/80 |

  Probes add kills only for `leaked_hold`, the bug that mostly shows as refusals: 12 of
  the 14 are a refused probe the model enables, 1 a taken probe's line (`mismatch_probe`) and 1 a lane line; the
  no-probe catch is an overdraw on a lane line. Probes change nothing for the state bugs.
  A fixed probe order (deposits first) caught 0 of 20 in a trial run, not kept here:
  the deposits filled both accounts and every later guard passed. "Showed" for
  `torn_transfer` also counts steps an order may explain; not classified.
- **Held schedules.** `early_count` and `ack_before_apply` fail `held_return` 100/100,
  `late_clock` fails `held_apply` 100/100, every hold met (`holds_unmet` in `run.json`),
  each with a wrong edge; the controls pass all 400 with 0 errors (`held errors` counts runs
  where a hold a correct driver can meet timed out). A correct driver can't meet lane 2's
  wait in `held_return`, which gives up after 20 ms; every other hold waits up to 100 ms.
- **Unforced, at `k > 1`.** Failed out of 200 runs (`k = 2` and `4`), each with a wrong
  edge unless noted:

  | driver bug | cases | walks | walks + probes |
  |---|---|---|---|
  | early_count | 12 | 26 | 26 |
  | late_clock | 19 | 33 | 27 |
  | ack_before_apply | 200 (140 with a wrong edge) | 138 (105) | 138 |

  Some runs with a wrong edge passed (walks: 22 `early_count`, 18 `late_clock`, 13
  `ack_before_apply`): a wrong edge is caught only when the order it forbids is the one
  that explains the state. `ack_before_apply` also failed 100/100 at `1 shared`, 69/100
  walks at `k = 1`, and 500 of 700 `1 replay` runs (every case with a deposit; the applier
  held until the step's state was read); it passed all 700 `1 fresh` runs.
- **Aim of guard cases in lanes** (correct store and driver; as expected out of 100 runs per case):

  | case | last input | 1 fresh | 1 shared | k = 2 | k = 4 |
  |---|---|---|---|---|---|
  | 3a66fffcb7ad | `audit()` taken | 100 | 100 | 100 | 100 |
  | 3d7a9302dffb | `deposit(A, 1)` taken | 100 | 100 | 100 | 100 |
  | 5692ef8c2d28 | `transfer(A, B, 1)` taken | 100 | 54 | 68 | 90 |
  | 7561ccb56ef4 | `transfer(A, A, 1)` refused | 100 | 48 | 67 | 93 |
  | 6003b282d603 | `transfer(B, A, 2)` refused | 100 | 42 | 30 | 5 |
  | fb8282bbdd51 | `deposit(A, 2)` refused | 100 | 40 | 21 | 6 |
  | d569ec77c43a | `transfer(A, B, 1)` refused | 100 | 0 | 0 | 0 |

  Over all cases: 55% at `1 shared` and `k = 2`, 56% at `k = 4`; 0 inconclusive. The
  balance-dependent refusals miss on any shared store: another case's deposits change the
  balance they need. This is why F0004 keeps guard cases at `k = 1`.
  `d569ec77c43a` has an empty prefix and needs A = 0, so no shared store can aim it.
- **Cost.** Every `spock trace` run took about 6 ms; at most 6 candidate (state, cut) pairs.
