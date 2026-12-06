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
  the lane's own count before the step returns.
- **Delays.** Each operation holds its locks 0-300 µs and returns 0-300 µs after letting
  go; a bug's window is 300 µs. Seeds fix dealing and delays, not the OS schedule, so a
  rerun's counts differ by a few runs.

## Results (100 seeds, `results/`)

- **Edges.** With the correct driver, 5,802 lane edges checked against the tickets, 0 wrong.
- **Correct runs pass.** 0 of 400 correct-store runs at `k > 1` failed, and no buggy-store
  run failed unless its bug showed.
- **Seeded bugs need `k > 1`.** None showed at `k = 1` (fresh, shared, or random). At
  `k > 1`, every run in which lost update or overdraft showed failed (lost update: 97/100
  and 100/100 case runs, 57 and 71 random; overdraft: 11 and 28 random). Torn transfer
  failed 25 of 62 and 30 of 63 runs where it showed: "showed" also counts a deposit or
  transfer that touched an account mid-transfer, which an order can often explain.
- **The generated cases reach only lost update.** Overdraft and torn transfer never showed
  in the `cases` workload: its only taken transfer is one case's, so no two transfers or a
  transfer and an audit overlap. Random inputs found all three.
- **Driver bugs.** Every run that failed under a driver bug had a wrong edge. Case runs:
  all 35 with a wrong edge failed. Random runs: 57 of 97 did; the other 40 had a wrong edge
  only between steps that commute.
- **Aim.** As expected: 55% at `k = 2`, 57% at `k = 4`, and 55% at `1 shared`; 100% at
  `1 fresh`. The misses come from sharing one store (deposits fill accounts to `CAP`), not
  from overlap. Inconclusive: 0 (every field observed, no hidden actions).
- **Cost.** Every `spock trace` run took about 6 ms; at most 7 candidate (state, cut) pairs.
