# F0006 stage 1b: pre-registration

Written 2026-12-06. The new class bugs did not exist yet, and nothing below had run on a
buggy store. The design is spock's F0006, "Stage 1b: the deciding test", which an
adversarial review of stage 1 asked for because stage 1 never ran (b).

## Model and store

- The model is `specs/bank/bank_cap8.spock`'s `four_accounts`: four accounts, `CAP = 8`,
  `n` in 1..=2.
- The store is the striped store from stage 1, built with `--features cap8`.
- Guard cases come from `spock check --cover guards --cases`: 7 cases, 5 with a prefix and
  no `audit`. Each gets every renaming of the accounts (the model is symmetric in them), 32
  cases in all. Before any run, `spock cases check` confirms every copy is a case of the
  model.

## Arms

Every arm gets the same per-seed budget: 24 lane inputs, then 41 sequential calls.

- **A:** walks of 24 inputs drawn uniformly from the 41 inputs, split over `k` lanes, then
  all 41 probes.
- **B:** the 32 cases in a seeded order, packed greedily into groups whose cases share no
  account. A group's prefixes are dealt round-robin to `k` lanes, its last inputs go after
  the barrier (refused first), and each group runs on a fresh store. Groups are added
  while the lane inputs stay within 24 and the last inputs within 41; the final group's
  run then takes the remaining sequential budget as probes. On average B used 22.1 lane
  inputs per seed on the correct store.
- **C:** the first case in B's order runs in lane 1. The other `k - 1` lanes walk over
  inputs that touch none of its accounts (no `audit`), 24 lane inputs in all. Its last
  input goes after the barrier, then 40 probes.

Each run records three things apart:

- **trace:** `spock trace --strict` under `--log` exits 14.
- **miss:** a case's last input didn't get its expected outcome, counted only when the
  trace passed.
- **assertion:** one of `check.rs`'s assertions failed, after each lane step, after the
  lanes, or after the probes.

## Correct store, measured before any class bug (100 seeds, two reruns; `results/1b/correct_store.txt`)

- **Gates:** 0 trace failures, 0 misses and 0 assertion failures in every arm, at `k` = 2
  and 4, in both reruns.
- **Walk reach:** A's walks hit a deposit refused at the cap in 1-2 of 100 runs. Together
  with the simulation in F0006 (transfer to a full account in 0.9%), that meets F0006's
  bar of at least two guards reached in under 5% of runs. C's walks run on fewer accounts
  and reach the cap in 13-27%.

## Bugs

Three new class bugs, written by another agent that sees only `store.rs`, never this file,
`check.rs`, the harness or F0006. Each must couple accounts the model calls independent,
and at least two must do harm only at a guard boundary. `stale_row`, `lost_update`,
`total_guard` and `held_leak` stay as controls.

## Rule (F0006, stage 1b)

Runs are `k` = 2 and 4, 100 seeds, two reruns. A seed counts as a catch for an arm if any
of its runs caught. The columns are trace only; trace or miss; and trace, miss or
assertion. Misses count only because the gate above held.

- **(b) earns a feature RFD** if B or C beats A, within the same column, by at least 10 of
  100 seeds at `k = 4`, in both reruns, on at least one class bug.
- **F0006 closes** if A with assertions catches every class bug in at least 90 of 100
  seeds and B adds nothing in the trace-or-miss column. The input strategy then doesn't
  matter and the oracle does.
- **Otherwise** the result is inconclusive and F0006 stays open.

## Check 2: fresh seeds and concentrated walks

Pre-registered on 2026-12-07, after stage 1b's results and Fable's review of them, before
this check ran. Stage 1b met its rule only at the bar, and only on `hot_mask`. The review
raised three problems:
- The two reruns share seeds, so they aren't independent.
- B's packer stopped at the first conflicting case, so most groups ran with no concurrency.
- A, walks spread over all four accounts, is the weakest reasonable walk.

The check:
- **Seeds:** 101-200, one run each, at `k` = 2 and 4, on every bug.
- **B's packer:** skips a conflicting case instead of closing the group at it. B now uses
  24 lane inputs per seed, the same as A.
- **New arm A2:** walks over the inputs that touch only a seeded pair of accounts, with no
  `audit`, under the same budget.
- **Gates** (correct store, seeds 101-200, `/tmp/f6c-none`): every arm had 0 trace
  failures, 0 misses and 0 assertion failures.

The rule, at `k = 4`:
- **(b) earns a feature RFD** if B beats both A and A2 by at least 10 of 100 seeds on at
  least one class bug (`hot_mask`, `floor_cache`, `slack_cache`).
- **The finding is "bias the walks"** if A2 comes within 5 seeds of B on every class bug
  where B beat A. F0006 then closes in favour of a walk-weighting option in F0004.
- **Otherwise** the result is inconclusive.
