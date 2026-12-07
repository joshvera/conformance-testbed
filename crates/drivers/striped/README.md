# striped-driver: F0006 stage 1

This crate asks whether F0004 as specified, or a stress test with invariant assertions,
already catches the bug class that spock's F0006 targets. F0006 is the idea of running
guard cases in lanes on separate keys. The design and rule are in `PREREG.md`, committed
before any class bug existed (0850045). The bugs were committed separately, as their author
wrote them (the next commit).

    cargo build --release -p striped-driver
    SPOCK_BIN=path/to/spock target/release/f0006 /tmp/f6 100 1

`spock` must be built from spock's `claude/rfd0019-prototype` branch.

## Result: F0006 closes

At `k = 4`, out of 100 seeds per rerun:

| bug | kind | walks + probes (F0004) | stress + assertions |
|---|---|---|---|
| stale_row | shared stripe state | 71, 72 | 98, 99 |
| total_guard | guard reading stripe-wide state | 14, 19 | 100, 100 |
| held_leak | guard-only leak | 5, 6 | 90, 89 |
| lost_update | control | 60, 58 | 94, 99 |
| overdraft | control | 38, 39 | 52, 55 |
| none (correct store) | gate | 0, 0 | 0, 0 |

Both oracles passed the gate: neither failed a run on the correct store, at `k` = 2 or 4.

The rule closes F0006 when every class bug is caught in at least 50 of 100 seeds at
`k = 4`, in both reruns, by either oracle. Every class bug cleared that bar: `stale_row` by
both oracles, the other two by the stress test alone. `k = 2` and the failure kinds are in
`results/rerun{1,2}.md`, and per-run rows are in `results/rerun{1,2}.json.gz`.

## What it says beyond the rule

- **The stress test wins by asserting on state the model doesn't have.** It checks the
  stripe totals, the reservations and the ledger. `total_guard` is caught because another
  thread's check sees a stripe total that disagrees with its balances mid-operation, not
  because a wrong decision was seen. `held_leak` is caught by the check that no
  reservation is left once nothing is in flight. F0004 sees only the model's state, so it
  catches these two only when a wrong decision leaves a visible mark:
  - `total_guard`: an account over the cap, seen on a lane line or a taken probe.
  - `held_leak`: a probe refused that the model enables (`refused_enabled`, 5 and 6 of 100).
- **F0004 is weakest on guard-only bugs.** This matches the bank store, where probes caught
  `leaked_hold` in 14 of 123 runs where it showed. It is cheap to add and catches what no
  model-only oracle sees, but rarely.
- **Limits.** The bugs' author was another agent of the same model, given only `store.rs`.
  It never saw the assertions or the harness. The assertions were written by the store's
  author, who knew the class, though not the bugs. The bank's torn transfer and leaked
  hold were not ported as controls.

## Stage 1b: guard cases on separate keys against walks (`PREREG_1B.md`)

This stage uses `--features cap8`, a model with `CAP = 8` where walks rarely reach the cap
guards. The three class bugs couple accounts the model calls independent and do harm only
near a limit. Another agent wrote them blind, after the harness and the correct-store
gates were committed. Arms:
- **A:** walks plus probes.
- **B:** guard cases with per-key copies, grouped on disjoint accounts.
- **C:** one case, plus walks on the other accounts.

Every arm gets 24 lane inputs and 41 sequential calls per seed. The table gives seeds
caught out of 100, for reruns 1 and 2 (`results/1b/table.md`). The trace columns count a
trace failure or a missed case (there were none); the +assert columns add `check.rs`.

| bug | k | A trace | B trace | C trace | A +assert | B +assert | C +assert |
|---|---|---|---|---|---|---|---|
| hot_mask | 4 | 0, 0 | 10, 12 | 2, 3 | 0, 0 | 10, 12 | 2, 3 |
| floor_cache | 4 | 7, 3 | 0, 0 | 3, 3 | 7, 3 | 0, 0 | 3, 3 |
| slack_cache | 4 | 1, 2 | 6, 6 | 8, 11 | 1, 2 | 6, 6 | 8, 11 |
| stale_row | 4 | 79, 77 | 50, 50 | 91, 91 | 79, 77 | 50, 50 | 91, 91 |
| total_guard | 4 | 5, 4 | 2, 2 | 32, 30 | 99, 99 | 74, 76 | 100, 100 |
| held_leak | 4 | 11, 10 | 0, 0 | 12, 5 | 14, 18 | 0, 0 | 27, 19 |
| lost_update | 4 | 58, 62 | 0, 0 | 76, 81 | 58, 62 | 0, 0 | 76, 81 |
| overdraft | 4 | 51, 48 | 0, 0 | 24, 20 | 51, 48 | 0, 0 | 24, 20 |
| none | 4 | 0, 0 | 0, 0 | 0, 0 | 0, 0 | 0, 0 | 0, 0 |

Under the pre-registered rule, B beats A by at least 10 seeds at `k = 4` in both reruns on
`hot_mask`, at 10 and 12 against 0. So (b) earns a feature RFD, and only just: one bug of
three, right at the bar.

The two strategies catch different bugs:
- A never caught `hot_mask` in 400 runs, because its walks rarely push an account past half
  the cap.
- B caught none of the bugs that need two operations on one account (`lost_update`,
  `overdraft`, `held_leak`) or a source account left nearly empty (`floor_cache`).

The assertions add nothing for the three new bugs, which harm without breaking what
`check.rs` checks.

### Check 2: fresh seeds, a packer that skips conflicts, and concentrated walks

This check is pre-registered in `PREREG_1B.md`. It runs seeds 101-200, one run each.
Arm A2 is walks confined to a seeded pair of accounts. B's packer now skips a conflicting
case instead of stopping at it, so B uses its full 24 lane inputs. At `k = 4`, seeds caught
out of 100 (all of it is in `results/1b/check2_table.md`):

| bug | A | A2 | B | C | A +assert | A2 +assert | B +assert | C +assert |
|---|---|---|---|---|---|---|---|---|
| hot_mask | 0 | 5 | 21 | 4 | 0 | 5 | 21 | 4 |
| floor_cache | 7 | 1 | 0 | 1 | 7 | 1 | 0 | 1 |
| slack_cache | 0 | 24 | 7 | 9 | 0 | 24 | 7 | 9 |
| stale_row | 83 | 99 | 99 | 97 | 83 | 99 | 99 | 97 |
| total_guard | 5 | 44 | 1 | 33 | 100 | 100 | 100 | 100 |
| held_leak | 7 | 13 | 0 | 5 | 12 | 48 | 0 | 31 |
| lost_update | 69 | 98 | 0 | 92 | 69 | 99 | 0 | 92 |
| overdraft | 40 | 27 | 0 | 18 | 40 | 27 | 0 | 18 |
| none | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

By the rule, (b) earns a feature RFD:
- On `hot_mask`, B beats A by 21 and A2 by 16.
- A2 doesn't come within 5 of B on the bug where B beat A, so the finding isn't just "bias
  the walks".

Concentrated walks are also strong:
- A2 beats B on `slack_cache` (24 to 7).
- A2 beats every other arm on the same-key bugs.

So the arms find different bugs. Keyed guard cases reach boundary states walks rarely
reach, and concentrated walks make the same-key overlaps that guard cases on separate keys
never make.
