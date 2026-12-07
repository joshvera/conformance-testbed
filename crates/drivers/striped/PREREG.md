# F0006 stage 1: pre-registration

Written 2026-12-06, before any class bug existed. F0006 is spock's
`docs/rfds/F0006-keyed-case-lanes.md`. Stage 1 asks whether F0004 as specified, or a stress
test with invariant assertions, already catches the class of bugs F0006 targets.

## Store

`src/store.rs`: four accounts (A, B, C, D) behind two lock stripes. Account `a` is in stripe
`a % 2`. A stripe's lock covers its accounts' balances, their transfer reservations
(`held`), the stripe's running total and its op count. Transfers reserve under `from`'s
stripe lock, then apply under both stripe locks. Deposits also add to a store-wide ledger.
The model is `specs/bank/bank.spock`'s `four_accounts`, which has none of the stripes,
reservations, totals or the ledger.

## Oracles

- **F0004 (arm A):** walks of 24 inputs drawn uniformly from the model's 41, split evenly
  over `k` lanes, with driver-counted clocks. Then one stutter-only barrier, then all 41
  inputs probed once, alone, in a seeded order. The check is `spock trace --strict` under
  `--log`. A catch is exit 14. That makes 65 driver calls per run.
- **Baseline:** `src/check.rs`, written with the correct store before any class bug and
  never shown to the bugs' author. After every operation, and once more with nothing in
  flight, it checks a consistent snapshot taken under every stripe lock and the ledger
  lock:
  - every balance is in 0..=CAP;
  - no reservation is negative, and none is left once nothing is in flight;
  - each stripe's total equals the sum of its balances;
  - all balances sum to the ledger.

  The walks run on `k` threads with 64 driver calls in total, the closest even split to
  65. A catch is a failed assertion.
- **Gate:** on the correct store, each oracle must fail 0 of its runs. Otherwise its
  catches don't count.

## Bugs

- **Class bugs:** three, one of each kind F0006 names:
  - a bug in shared stripe state;
  - a guard that reads a global counter;
  - a guard-only leak.

  A separate agent writes them, given only `src/store.rs` and the class description, as
  new `Bug` variants in safe Rust. It doesn't see `check.rs`, `lib.rs`, F0006 or this
  file. Each must need two operations in flight. Whether they touch the same key, or keys
  the model calls independent, is up to the author.
- **Controls:** `lost_update` and `overdraft`, the bank store's bugs ported to stripes. The
  bank's torn transfer and leaked hold were not ported.

## Runs

- `k` = 2 and 4, seeds 1..=100, two reruns of the whole matrix (same seeds, new OS
  schedules).
- Each operation holds its locks for a random 0..=300 µs and returns 0..=300 µs after
  letting go. A bug's window is 300 µs.
- spock is the `claude/rfd0019-prototype` build.
- k = 1 cases are left out: F0006 counts them in neither budget, and every class bug needs
  two operations in flight.

## Rule (F0006, stage 1)

F0006 closes if, for every class bug, F0004 or the baseline catches it in at least 50 of
100 seeds at `k = 4`, in both reruns. Otherwise it goes to stage 2 for the bugs neither
catches that often.

The rule is evaluated as written, whatever the numbers suggest. Before running, I expect
walks with probes or the baseline to close it.
