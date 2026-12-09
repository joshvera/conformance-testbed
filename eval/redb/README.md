# redb as a Vrai case study

This directory runs the redb case study: redb's `StorageBackend` is a Vrai effect
(F0014), the Spock model `specs/redb/redb.spock` describes the storage protocol of a
committing, crashing, reopening redb, and the driver `crates/drivers/redb` checks
real redb against it, op by op, under power loss.

Versions: redb 5f36b26 (HEAD at the time of writing; feature `v5`, default) and redb
4.1.0 6ed1f98 (feature `v4`). Spock and the Lean checker: joshvera/spock-composed-semantics
branch `claude/project-thread-y9raim` (a5f3b91 for the campaigns, 80189d3 for cert5).
Testbed: 4ccee77 for the campaigns, ea85613 and 3012440 for the certificates.

## What is modelled

- **Effect.** `interface Disk { new; io(self, w: W, fail: Bool) -> (Disk, Power) }`.
  One `io` is one storage call: a page write, a header write, a sync, a grow or a trim.
  `fail` asks the handler to lose power at that call; the result is `On` or
  `Off(img)`, the disk image that survives.
- **Handlers.** `Reorder` keeps unsynced writes pending and lets power loss keep any
  subset of them (the POSIX contract redb assumes). `Strict` makes every write durable
  at once. Substituting `Strict` for `Reorder` is the handler-substitution story:
  `Strict` is a refinement of the disk, not of what redb assumes.
- **Store.** `redb.spock` holds two keys `a`, `b`, the version history, the two-slot
  header with its primary bit, two-phase and recovery flags, and the pending pages.
  Actions: `commit` (durable or not), `abort`, `check` (check_integrity), `reopen`
  (recovery). Trace lines carry the ops: `{op:"Disk.io", args:[W, fail], res:...}`.
- **Abstract spec.** `specs/redb/store.spock` is an atomic store: commits are atomic,
  a crash keeps the last durable commit or a later one, open returns it.
  `State::as_store` maps the concrete state onto it.

The walks found five protocol facts the redb docs do not state, now in the model:

1. A durable commit that frees pages is followed by a non-durable epilogue commit.
2. `check_integrity` with a pending non-durable commit writes it durably as a new version.
3. Open finalizes a one-phase header by taking the secondary slot when it is newer,
   and falls back to the other slot when that slot's pages are missing.
4. A repair commit carries its base version's roots, and an interrupted open repeats
   the same slot byte for byte.
5. Transaction ids are reused, so the driver names commit slots by their bytes.

## Results

Campaigns ran on Jog runners (16 vCPU) at testbed 4ccee77.

| Run | Walks | Result |
|---|---|---|
| clean, `Reorder` | 4,800 (288,000 trace lines, 895,663 ops, 14,067 power losses) | 0 rejected |
| `Strict` handler substituted | 400 | 242 rejected (198 on state, 44 on ops) |
| 22 seeded faults × 100 walks | 2,200 | 21 of 22 faults caught |
| redb 4.1.0, default walks | 400 | 400 rejected; 312 redb refusals at check_integrity |
| redb 4.1.0, no check, 200 KB values | 4,000 | 71 open-time assertion failures (grow-crash bug) |

**Faults.** The faults sit at the effect boundary (`src/fault.rs`, `REDB_FAULT`):
sync semantics (4), lost or misdirected writes (2), stale reads, grow/trim/len (3),
header bits and slots (8), write and sync ordering (4). Caught by the trace (ops or
state): 18. Caught only because redb itself refused the image: `write_lost`,
`page_misdirect`, `len_lies`. Missed: `read_stale`, which is equivalent on these
workloads: in 200 clean walks redb made 23,559 reads and none read a byte whose synced
and latest values differ, because redb keeps the pages it has written but not synced in
its own cache. With `REDB_CACHE=16384` (a 16 KiB cache) about half of the
reads are of unsynced bytes, but redb then also writes pages of uncommitted and aborted
transactions when it evicts them, which the model does not yet allow: the driver stops on
"a data write in an action with no version". Detection rates below 100 of 100 walks: `sync_noop` 92,
`sync_header_only` 92, `trim_ignored` 82, `sync_data_only` 74, `sync_drops_last` 71.
`extra_sync` and `header_twice` do not lose data; they are caught because the ops
differ from the protocol, which measures op precision, not durability.

**redb 4.1.0.** Both known bugs show through Spock. check_integrity drops a pending
non-durable commit (fixed in 4.2.0): the driver sees redb refuse or the state diverge
at `check`. A crash after growing the file without a sync leaves a header longer than
the file, and open fails `assertion failed: storage.raw_file_len()? >= header.layout().len()`.
Seven to nine walks in the grow run diverge for a third reason: 4.1.0 also repairs a
never-committed database on open, which the 5f36b26 model does not allow. That is a
protocol difference between versions, not a bug.

## Certificates

`as_store` is checked as a refinement of `store::main` by `spock check`, emitted as a
binary certificate and checked by the Lean checker (`spockcert --chunk j/k`, 16
chunks). Models bound the number of versions (`VMAX`) and values per key (`NV`).

| Model | Handler | VMAX, NV | States | Edges | Lean |
|---|---|---|---|---|---|
| `cert` | Reorder | 3, 3 | 243,022 | 3,629,638 | pass, 364 s |
| `cert_strict` | Strict | 3, 3 | 111,811 | 1,872,905 | pass, 219 s |
| `cert5` | Reorder | 5, 2 | 3,786,132 | 49,301,319 | pass, 39 min (4 jobs × 4 chunks) |

Two seeded wrong mappings in `as_store` fail the check, so the pass is not vacuous.
`cert5`: `spock check` explores it in 112 s (1.18e9 transitions generated). The binary
certificate is 221 MB (58 B/state); emission takes 89 s and 30.6 GB. Each of the 16 Lean
chunks loads in 7.5 to 9.3 min, checks in 25 to 32 min, and peaks at 5.7 GB, so the 16 do
not fit one 64 GB runner; the workflow spreads them over 4 jobs (about 10 CPU-hours in
all). Smaller variants: `cert4` (VMAX 4, NV 2) has 331,092 states; `cert4` with NV 3 ran
out of 64 GB during emission.

## Running

```
cargo test -p redb-driver --release --test replay   # knobs: REDB_MODEL WALKS SEED0 STEPS FAULT CHECK OPS TRACE DUMP
python3 eval/redb/run.py clean|faults               # needs SPOCK_BIN = the F0014 spock
```

The Jog workflow is `.github/workflows/redb.yml` in spock-composed-semantics, started
by pushing `ci/redb/dispatch.json` (`testbed_ref`, `campaigns`, `certs`).
