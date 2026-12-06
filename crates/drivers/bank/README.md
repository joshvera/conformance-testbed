# bank-driver: F0004's edge-soundness experiment (drafted as RFD0019)

A bank store with a lock per account (`src/store.rs`), driven by `k` lanes at once with the
lane clocks, stutter-only barrier and last inputs of spock's F0004 (`src/lib.rs`), against
`specs/bank/bank.spock`'s `two_accounts`. Each operation takes a ticket from one global
counter while it holds its locks: the true order, which only the experiment reads.

    cargo build --release -p bank-driver
    spock check specs/bank/bank.spock --model two_accounts --cover guards --cases /tmp/bank-cases
    SPOCK_BIN=path/to/spock target/release/rfd0019 /tmp/bank-cases /tmp/bank-out 100

`spock` must be built from F0004's prototype branch (`claude/rfd0019-prototype`):
stutter-only lines, `--strict` under `--log`, `spock types --lanes`. `generated.rs` is
`spock types ... --lang rust --lanes`.

## What it runs

- **Workloads.** `cases`: the 7 generated guard and action cases (`--cover guards`), dealt to
  lanes round-robin after a seeded shuffle, all on one store from one `init`; each case's
  last input after the barrier. `random`: 12 random inputs split evenly over the lanes, no
  last inputs.
- **k.** `1 fresh` runs each case alone on a fresh store through the lane code; `1 shared` is one
  lane giving every case on one store; then 2 and 4.
- **Store bugs.** `lost_update`, `overdraft`, `torn_transfer` (see `store.rs`). "Bug showed"
  counts runs where the bug did something a correct store couldn't.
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
  go; a bug's window is 300 µs. Seeds fix dealing and delays, not the OS schedule, so a
  rerun's counts differ by a few runs.

## Results (100 seeds, `results/`)

- **Edges are true by construction for a driver that keeps the contract.** Every ticket is
  taken before its step returns. The 7,058 edges from the two contract-keeping drivers
  (`none`, `applier_waits`), 0 wrong, check the lane code; the held schedules check that a
  broken rule is seen.
- **Correct runs pass.** 0 of 1,200 runs at `k > 1` with a correct store and a
  contract-keeping driver failed; no buggy-store run failed unless its bug showed.
- **Seeded bugs need `k > 1`.** None showed at `k = 1`. The generated cases caught lost
  update in every run it showed in (97/100 at `k = 2`, 100/100 at `k = 4`) and never
  showed overdraft or torn transfer. Random inputs caught lost update (57 and 74 runs at
  `k = 2`, `4`) and overdraft (9, 29) in every run each showed in, and torn transfer in 19
  of 60 and 22 of 65 ("showed" also counts steps an order may explain; not classified).
- **Held schedules.** `early_count` and `ack_before_apply` fail `held_return` 100/100,
  `late_clock` fails `held_apply` 100/100, every hold met (`holds_unmet` in `run.json`),
  each with a wrong edge; the controls pass all 400 with 0 errors (`held errors` counts runs
  where a hold a correct driver can meet timed out). A correct driver can't meet lane 2's
  wait in `held_return`, which gives up after 20 ms; every other hold waits up to 100 ms.
- **Unforced, at `k > 1`.** `early_count` failed 14 of 200 case runs and 33 of 200 random
  runs, `late_clock` 20 and 24, every failure with a wrong edge. `ack_before_apply` failed
  200 of 200 and 138 of 200 (92 of the 338 with no wrong edge: 58 case, 34 random), and 100/100 at `1 shared`; it passed
  all 700 `1 fresh` runs and failed 500 of 700 `1 replay` runs (every case with a deposit;
  the applier held until the step's state was read).
- **Aim** (correct store and driver; as expected out of 100 runs per case):

  | case | last input | 1 fresh | 1 shared | k = 2 | k = 4 |
  |---|---|---|---|---|---|
  | 3a66fffcb7ad | `audit()` taken | 100 | 100 | 100 | 100 |
  | 3d7a9302dffb | `deposit(A, 1)` taken | 100 | 100 | 100 | 100 |
  | 5692ef8c2d28 | `transfer(A, B, 1)` taken | 100 | 54 | 67 | 96 |
  | 7561ccb56ef4 | `transfer(A, A, 1)` refused | 100 | 48 | 67 | 95 |
  | 6003b282d603 | `transfer(B, A, 2)` refused | 100 | 42 | 29 | 3 |
  | fb8282bbdd51 | `deposit(A, 2)` refused | 100 | 40 | 23 | 4 |
  | d569ec77c43a | `transfer(A, B, 1)` refused | 100 | 0 | 0 | 0 |

  Over all cases: 55% at `1 shared` and `k = 2`, 57% at `k = 4`; 0 inconclusive.
  `d569ec77c43a` has an empty prefix and needs A = 0, so no shared store can aim it.
  `1 fresh` runs each case alone through the lane code, observed only at the barrier;
  `1 replay` is RFD0016's replay.
- **Cost.** Every `spock trace` run took about 6 ms; at most 6 candidate (state, cut) pairs.
