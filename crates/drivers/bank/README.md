# bank-driver: RFD0019's edge-soundness experiment

A bank store with a lock per account (`src/store.rs`), driven by `k` lanes at once with the
lane clocks, stutter-only barrier and last inputs of spock's RFD0019 (`src/lib.rs`), against
`specs/bank/bank.spock`'s `two_accounts`. Each operation takes a ticket from one global
counter while it holds its locks: the true order, which only the experiment reads.

    cargo build --release -p bank-driver
    spock check specs/bank/bank.spock --model two_accounts --cover guards --cases /tmp/bank-cases
    SPOCK_BIN=path/to/spock target/release/rfd0019 /tmp/bank-cases /tmp/bank-out 100

`spock` must be built from RFD0019's prototype branch (`claude/rfd0019-prototype`):
stutter-only lines, `--strict` under `--log`, `spock types --lanes`. `generated.rs` is
`spock types ... --lang rust --lanes`.

## What it runs

- **Workloads.** `cases`: the 7 generated guard and action cases (`--cover guards`), dealt to
  lanes round-robin after a seeded shuffle, all on one store from one `init`; each case's
  last input after the barrier. `random`: 12 random inputs split evenly over the lanes, no
  last inputs.
- **k.** `1 fresh` is RFD0016's replay (each case alone on a fresh store); `1 shared` is one
  lane giving every case on one store; then 2 and 4.
- **Store bugs.** `lost_update`, `overdraft`, `torn_transfer` (see `store.rs`). "Bug showed"
  counts runs where the bug did something a correct store couldn't.
- **Driver bugs.** `late_clock` reads the clock after the step returns; `early_count` raises
  the lane's own count before the step returns; `ack_before_apply` hands deposits to an
  applier thread that applies them 2 ms later and returns `Took` at once, showing nothing.
  `applier_waits` is its control: the same applier, with the step waiting for it.
- **Held schedules** (`k = 2`, correct store): lane 1 deposits 2 into A and lane 2 audits.
  `held_return`: lane 2 waits until lane 1's count says it returned, and lane 1 pauses 2 ms
  between its count or ack and the store getting the deposit. `held_apply`: lane 2 waits
  until the deposit took effect, and lane 1 takes 2 ms to return.
- **Delays.** Each operation holds its locks 0-300 µs and returns 0-300 µs after letting
  go; a bug's window is 300 µs. Seeds fix dealing and delays, not the OS schedule, so a
  rerun's counts differ by a few runs.

## Results (100 seeds, `results/`)

- **Edges are true by construction for a driver that keeps the contract.** Every ticket is
  taken before its step returns, so a clock read after a return and before an issue can't
  point the wrong way. The 7,248 edges from the two contract-keeping drivers (`none`,
  `applier_waits`), 0 wrong, show that the lane code implements the rule; the driver bugs
  show that the check sees it broken.
- **Correct runs pass.** 0 of 1,200 runs at `k > 1` with a correct store and a
  contract-keeping driver failed, and no buggy-store run failed unless its bug showed.
- **Seeded bugs need `k > 1`.** None showed at `k = 1`. The generated cases caught lost
  update in every run it showed in (97/100 at `k = 2`, 100/100 at `k = 4`) and never
  showed overdraft or torn transfer: their only taken transfer is one case's. Random
  inputs, which keep going after a refusal and have no barrier probes, caught lost update
  (57 and 71 runs at `k = 2`, `4`) and overdraft (11, 28) in every run each showed in, and
  torn transfer in 25 of 62 and 30 of 63. "Showed" for torn transfer also counts a step
  that touched an account mid-transfer, which an order may explain; those runs aren't
  classified.
- **Driver bugs, held.** `held_return` fails `early_count` and `ack_before_apply` in 100 of
  100 runs, each with a wrong edge; `held_apply` fails `late_clock` in 84 of 100 (the other
  16 lost the race and made no wrong edge). The controls pass all 400 held runs.
- **Driver bugs, unforced.** Mostly missed: `early_count` failed 16 of 1,000 case runs and
  24 of 300 random runs, `late_clock` 11 and 25. Every such failure had a wrong edge; 46
  random runs had one only between steps that commute and passed. `ack_before_apply`
  failed 300 and 207, 276 of them with no wrong edge: its `Took` claims a deposit that
  hasn't happened, and a later step on the same lane sees that, even at `1 shared`.
- **Aim** (correct store and driver; as expected out of 100 runs per case):

  | case | last input | 1 fresh | 1 shared | k = 2 | k = 4 |
  |---|---|---|---|---|---|
  | 3a66fffcb7ad | `audit()` taken | 100 | 100 | 100 | 100 |
  | 3d7a9302dffb | `deposit(A, 1)` taken | 100 | 100 | 100 | 100 |
  | 5692ef8c2d28 | `transfer(A, B, 1)` taken | 100 | 54 | 66 | 92 |
  | 7561ccb56ef4 | `transfer(A, A, 1)` refused | 100 | 48 | 64 | 94 |
  | 6003b282d603 | `transfer(B, A, 2)` refused | 100 | 42 | 32 | 5 |
  | fb8282bbdd51 | `deposit(A, 2)` refused | 100 | 40 | 24 | 6 |
  | d569ec77c43a | `transfer(A, B, 1)` refused | 100 | 0 | 0 | 0 |

  Over all cases: 55% at `1 shared` and `k = 2`, 57% at `k = 4`. The aggregate hides the
  split: `audit` and `transfer(A, A, 1)` test nothing state-dependent once reached, while
  the three guard cases that depend on balances fall to 0-6% at `k = 4`. `1 fresh` runs
  each case alone through the same lane code with `--log --strict`, without RFD0016's
  `--require-all-fields --max-stutters 0`. Inconclusive: 0 (every field observed, no
  hidden actions).
- **Cost.** Every `spock trace` run took about 6 ms; at most 7 candidate (state, cut) pairs.
