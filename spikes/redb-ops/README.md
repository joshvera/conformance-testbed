# Spike: redb's `StorageBackend` as a Vrai effect boundary

Dec 9, 2026. This is a half-day spike to confirm or kill redb as a Vrai case study (see
`research/reports/Vrai case study candidates (Fable, Dec 9).md` in project files).

Pinned commits:
- redb `5f36b26` (HEAD, v5.0.1 line) and v4.1.0 `6ed1f98` (before the 4.2.0 crash fixes).
- No Spock model yet. No FuzzTLA, TLC, Apalache or generic checker is involved.

## What it does

`src/main.rs` wraps redb in a logging `StorageBackend`. Every `write`, `set_len` and
`sync_data` is recorded. Random walks then mix:

- **Commits** (60% `Durability::Immediate`, otherwise `None`; two-phase on or off; inserts and
  removes over 8 keys, values up to `BIG` bytes).
- **`check_integrity`** (probability `P_CI`).
- **Crashes** (probability `P_CRASH`). A crash picks an op index, half the time inside the last
  commit, and builds the disk image: the durable bytes plus a random subset of the
  not-yet-synced writes (probability `p_keep`, applied in order).

After a crash, three checks must hold:
- the image opens;
- `check_integrity` passes;
- the recovered state lies between the last durable commit (or the previous recovery's
  state) and the last commit begun.

Then a second, logged reopen starts the next epoch, so a crash during repair is possible.
Each walk runs in its own process, because redb 4.1.0 aborts on panics inside destructors.

Each commit, `check_integrity` and open is classified into an op shape:

| Symbol | Meaning |
|---|---|
| `H<len>@<off>` | header write |
| `D` | a run of data-page writes |
| `G` / `T` | grow / truncate the file |
| `F` | sync |

```
cargo build --release
./target/release/redb-ops-spike WALKS STEPS P_KEEP          # env: BIG, P_CI, P_CRASH
cargo build --release --no-default-features --features v4 --target-dir target4
```

## Results

**HEAD, 5,000 walks × 40 steps, `BIG=200000`: 0 violations.** That covers 126,141 commits
and 44,948 crashes.

Op shapes per class:

| Class | Shapes | Most common |
|---|---|---|
| commit, `None` durability (any 2PC) | 1 | nothing, or `G F` when it grows |
| commit, `Immediate`, 1PC | 5 (+2 when growing) | `H320@0 D F` (`G F` in front when growing) |
| commit, `Immediate`, 2PC | 5 (+2 when growing) | `H320@0 D F H320@0 F` |
| `check_integrity` | 6 (+2 when growing) | `H320@0 D F`, `F H F H F` |
| open after crash | 4 | 1, 2, 4 or 5 header-write-then-sync pairs |

The variants within a class are a trailing `T` (the allocator trims free space at the end of
the file), a missing `D` (no dirty pages), and one header write before the data instead of
after.

**v4.1.0 reproduces two of the three 4.2.0 crash bugs** through this boundary alone:

- **Crash while growing the file leaves it unopenable.** `assert!(raw_file_len >=
  layout.len())` panics at open (`page_manager.rs:231`). It hits 26 of 1,000 crash-only walks
  at `BIG=200000`, and 7 of 10,000 at `BIG=20000`. The op shape shows the cause directly: v4.1.0
  grows the file with `G H D F` (no sync between the grow and the header write); HEAD uses
  `G F H D F`.
- **`check_integrity` discards `Durability::None` commits.** Every walk with
  `check_integrity` and no crashes flags it ("state changed by check_integrity"); HEAD has
  none.
- **Not reproduced:** the double crash during repair. There were 0 hits in 10,000 crash-only
  walks. The few window violations seen in mixed runs coincide with `check_integrity`, so
  they may be the None-commit bug instead.

## Verdict for the case study

**Confirmed.** The pre-registered confirm bar was: per-commit op shapes are a function of
(durability, 2PC, grew), with roughly six shapes or fewer, and a 4.2.0 bug reproduces on
v4.1.0.

- Shapes are 1–6 per class.
- Two of the three bugs reproduce. One of them, the grow bug, shows in the op trace itself,
  not only in the outcome.
- HEAD runs clean across 126k commits and 45k crash recoveries.

**Modelling decisions this exposes:**

- **`T`** depends on allocator state the model won't track. It has to be an optional op: a
  hidden, nondeterministic step in Vrai terms.
- **`D`** should be one "write pages" op per commit, not one op per page.
- **The open shapes** follow header flags, which belong to the model.
- **The crash model** (sync as the durability barrier, unsynced writes persisting in any
  subset) is the hypothesis this spike checked against HEAD, with 0 false alarms.
