# redb as a Vrai case study

This directory runs the redb case study: redb's `StorageBackend` is a Vrai effect
(F0014), the Spock model `specs/redb/redb.spock` describes the storage protocol of a
committing, crashing, reopening redb, and the driver `crates/drivers/redb` checks
real redb against it, op by op, under power loss.

Versions: redb 5f36b26 (HEAD at the time of writing; feature `v5`, default) and redb
4.1.0 6ed1f98 (feature `v4`). Spock and the Lean checker: joshvera/vrai (formerly
spock-composed-semantics); main 9053281 for the campaigns, 80189d3 for cert5.
Testbed: 8ccdb07 for the campaigns, ea85613 and 3012440 for the certificates.

## What is modelled

- **Effect.** `interface Disk { new; io(self, w: W, fail: Bool) -> (Disk, Power);
  reads(self) -> (Disk, Bool) }`. One `io` is one storage call: a page write, a header
  write, a sync, a grow or a trim. `fail` asks the handler to lose power at that call;
  the result is `On` or `Off(img)`, the disk image that survives. `reads` closes every
  step: it says that each read and `len()` redb made in the step returned what the disk
  holds. The driver compares every read against the bytes a fault-free disk would hold.
- **Cache eviction.** `W::Evict(c)` is a run of version `c`'s pages that redb's cache
  wrote back before the commit's first header write (`-1`: an aborted transaction's
  pages, or pages written during reads between actions). Power loss may keep any subset
  of the runs. Whether a partly lost version is still whole is decided by redb's own
  checksums: the driver opens a copy of the image and asks which header it serves.
- **Handlers.** `Reorder` keeps unsynced writes pending and lets power loss keep any
  subset of them (the POSIX contract redb assumes). `Strict` makes every write durable
  at once. Substituting `Strict` for `Reorder` is the handler-substitution story:
  `Strict` is a refinement of the disk, not of what redb assumes.
- **Store.** `redb.spock` holds two keys `a`, `b`, the version history, the two-slot
  header with its primary bit, two-phase and recovery flags, and the pending pages.
  Actions: `commit` (durable or not), `abort`, `check` (check_integrity), `reopen`
  (recovery), and `audit`, which checks the reads of a step that redb refused or
  panicked in. Trace lines carry the ops: `{op:"Disk.io", args:[W, fail], res:...}`.
- **Abstract spec.** `specs/redb/store.spock` is an atomic store: commits are atomic,
  and a power loss keeps the last durable state or the write it interrupted (a commit's,
  or check_integrity's), nothing else; open returns it. The interrupted write is in the
  abstract state (`a`, `b` while down), so a crash cannot invent a durable state.
  `State::as_store` maps the concrete state onto it. Until Dec 11 the crash clause took
  any pair of values, so a store that loses commits refined it; `specs/redb/breaks/`
  holds that store (`torn.spock`) and a redb mutant, and both must fail (`ci/breaks.py`).

The walks found five protocol facts the redb docs do not state, now in the model:

1. A durable commit that frees pages is followed by a non-durable epilogue commit.
2. `check_integrity` with a pending non-durable commit writes it durably as a new version,
   data pages included, unless its data is the durable version's (an epilogue). The model
   allowed a check with no pages, which loses the commit at the next open; the tightened
   abstract spec rejected it, and 300 walks (200 at the default cache, 100 at 16 KiB)
   conform with the constraint (`breaks/check-skips-pages.patch`).
3. Open finalizes a one-phase header by taking the secondary slot when it is newer,
   and falls back to the other slot when that slot's pages are missing.
4. A repair commit carries its base version's roots, and an interrupted open repeats
   the same slot byte for byte.
5. Transaction ids are reused, so the driver names commit slots by their bytes.

## Results

The campaign outputs are committed in [`runs/`](runs/MANIFEST.txt). Every number below is
asserted against them by [`test_runs.py`](test_runs.py), and
[`check_faults.py`](check_faults.py) replays one walk per fault and cache size
([`faults.tsv`](faults.tsv)) against redb and Spock and asserts the verdict, line and op
count the campaign recorded. `.github/workflows/redb.yml` runs both.

Campaigns ran on an M4 Max (16 cores) at testbed 8ccdb07, shared with other jobs (load
90 to 270), so wall times are not benchmarks. Walks are 60 steps unless noted.

| Run | Walks | Result |
|---|---|---|
| clean, `Reorder`, default cache | 4,800 (288,000 lines, 1,183,663 ops, 14,067 power losses) | 0 rejected |
| clean, `Reorder`, 16 KiB cache | 4,800 (288,000 lines, 1,470,718 ops, 18,557 power losses) | 0 rejected |
| `Strict` handler substituted | 400 | 242 rejected (221 on state, 21 on ops) |
| 22 seeded faults × 100, default cache | 2,200 | 21 of 22 caught, all by the trace |
| 22 seeded faults × 100, 16 KiB cache | 2,200 | 22 of 22 caught, all by the trace |
| redb 4.1.0, ops checked | 400 | 400 rejected (see below) |
| redb 4.1.0, state only, 25 steps | 400 | 201 rejected, all at `check` or `reopen` |
| redb 4.1.0, state only, no check, 200 KB values | 650 | 20 refused at `reopen` (grow-crash bug) |

**Trace size.** `Disk.reads` adds one op per line: 288,000 ops, +32% over the 895,663
ops of the model without reads.

**Faults.** The faults sit at the effect boundary (`src/fault.rs`, `REDB_FAULT`):
sync semantics (4), lost or misdirected writes (2), stale reads, grow/trim/len (3),
header bits and slots (8), write and sync ordering (4). With reads in the trace, every
caught fault is caught by the trace (ops, state or `Disk.reads`) before any redb
refusal; `write_lost`, `page_misdirect` and `len_lies`, formerly caught only by redb
refusing, are now caught by reads in 47, 49 and 31 of their walks. `read_stale` is
equivalent under the default cache: in 200 walks redb made 23,559 reads and none read a
byte whose synced and latest values differ, because redb serves its own unsynced pages
from its cache. With a 16 KiB cache it is caught in 100 of 100 walks (92 by reads).
Detection rates below 100 walks, default / 16 KiB cache: `sync_noop` 92 / 97,
`sync_header_only` 92 / 97, `trim_ignored` 86 / 83, `sync_data_only` 74 / 84,
`sync_drops_last` 71 / 82. `extra_sync` and `header_twice` do not lose data; they are
caught because the ops differ from the protocol, which measures op precision, not
durability.

**redb robustness.** Under `page_misdirect` with the 16 KiB cache, redb 5f36b26 panics
on the misdirected page (`range end index 20016 out of range`, btree_cursor.rs:463) and
panics again in the `ExtractIf` destructor during commit (btree_base.rs:712), which
aborts the process instead of returning a corruption error. 33 of the 100 walks were
lost this way; the other 67 were all caught.

**Driver bug, not redb.** An earlier "All roots are corrupted" refusal at the small
cache came from the driver dropping writes redb makes between actions; those writes are
now hidden `Evict(-1)` ops.

**redb 4.1.0.** With ops checked, all 400 walks diverge, 253 at the initial open, 74 at
`abort` and 61 at `commit`, because 4.1.0 lays out the one-phase header differently
(it writes the root into the primary slot without flipping). That is a protocol
difference between versions, so the remaining runs check observable state only
(`REDB_OPS=0`). Both known bugs then show through Spock after a conforming prefix:

- check_integrity drops a pending non-durable commit (fixed in 4.2.0). Of 400 walks,
  188 are refused at `check` (116 "check_integrity found the database corrupt", 68
  "Primary is corrupted despite 2-phase commit", 4 a panic `assertion failed: bit <
  self.len`) and 13 diverge on state.
- A crash after growing the file without a sync leaves a header longer than the file:
  20 of 650 walks are refused at `reopen` with `assertion failed:
  storage.raw_file_len()? >= header.layout().len()`, and no walk diverges before it.
  (This run stopped at 65 of 100 chunks to free the machine.)

## Certificates

`as_store` is checked as a refinement of `store::main` by `spock check`, emitted as a
binary certificate and checked by the Lean checker (`spockcert --chunk j/k`, 16
chunks). Models bound the number of versions (`VMAX`) and values per key (`NV`).

| Model | Handler | VMAX, NV | States | Edges | Lean |
|---|---|---|---|---|---|
| `cert_noevict` | Reorder, no eviction | 3, 3 | 243,022 | 3,629,638 | pass, 364 s |
| `cert_strict` | Strict | 3, 3 | 111,811 | 1,872,905 | pass, 219 s |
| `cert5` | Reorder | 5, 2 | 3,786,132 | 49,301,319 | pass, 39 min (4 jobs × 4 chunks) |

Two seeded wrong mappings in `as_store` fail the check, so the pass is not vacuous.
`cert5`: `spock check` explores it in 112 s (1.18e9 transitions generated). The binary
certificate is 221 MB (58 B/state); emission takes 89 s and 30.6 GB. Each of the 16 Lean
chunks loads in 7.5 to 9.3 min, checks in 25 to 32 min, and peaks at 5.7 GB, so the 16 do
not fit one 64 GB runner; the workflow spreads them over 4 jobs (about 10 CPU-hours in
all). The certified models predate eviction (`EVICT=false`); adding `reads` leaves
every state count unchanged. With eviction, `VMAX` 3 has 467,797 states, not yet
certified. Smaller variants: `cert4` (VMAX 4, NV 2) has 331,092 states; `cert4` with NV 3 ran
out of 64 GB during emission.

## Running

```
cargo test -p redb-driver --release --test replay   # knobs: REDB_MODEL WALKS SEED0 STEPS FAULT CHECK OPS TRACE DUMP
python3 eval/redb/run.py clean|faults [--cache N]   # needs SPOCK_BIN = the F0014 spock
# faults with the default cache: add --expect-missed read_stale; exits 1 on any other miss
```

`REDB_CACHE` sets redb's cache size in bytes. Campaigns run locally. CI
(`.github/workflows/redb.yml`) runs `test_runs.py` and `check_faults.py` with Spock built
from joshvera/vrai 9053281:

```
python3 -m unittest eval/redb/test_runs.py
SPOCK_BIN=path/to/spock python3 eval/redb/check_faults.py
```
