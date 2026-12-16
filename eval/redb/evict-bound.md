# Bounding eviction in redb's Reorder disk

Proposal against testbed `3c672a8` (including #44). The disk still receives
every `Evict(-1)` and can lose power at that operation. On success it skips
queuing that run. This applies equally before or after a grow. No abort,
trim, grow, sync, crash cut or versioned eviction is removed.

## Why this preserves the store observation

In [redb 5f36b26](https://github.com/cberner/redb/tree/5f36b26e3ab2c95380c91cbcf59d17fb4bf6073e/src),
`tree_store/page_store/cached_file.rs::flush_lowest_priority` writes dirty
pages to the backend before commit. In `transactions.rs`, `abort_inner_impl`
calls `rollback_all` and `rollback_growth`. In `tree_store/page_store/page_manager.rs`
these free the transaction's allocations, cancel still-buffered writes and
undo growth without publishing a header. Bytes already written can survive.
An aborted transaction never publishes a root for them. This argument
concerns version reachability, not byte erasure or protection against a
write to the wrong address.

The driver tags an abort's early writes with `NO_VERSION`
(`crates/drivers/redb/src/disk.rs`). In the model, deleting any such entry
from `pending` preserves both consumers. At sync, `apply` leaves the image
unchanged. At power loss, keeping it and dropping it recurse on the same
image and suffix in `survivors`, and only nonnegative versions get the
extra whole-page alternative. This holds for any prefix and future writes.
Thus the same headers and page sets reach `served`. Neither `State::as_store`
nor `store::main` changes. The shared `walk` handler also uses this shorter
queue. A trace inspecting the internal queue can see the difference.

Previously a zero-grow, mask-1 abort with no trim could append forever at
`n = 0`. Now only a returning non-durable commit can increase the queue
across steps. It consumes one version and leaves at most one new eviction
after the last sync. Growth syncs, successful durable commits, checks,
opens and power loss clear earlier writes. Thus at step boundaries
`pending.len() <= n <= VMAX`. Audit and abort can still run at the bound.
This is a safety check with deadlock checking disabled.

## Reproduction

Set `SPOCK_BIN` to the absolute path of Vrai `9053281`'s release Spock.
Run from the testbed root. The controls use Git and jq.

* `just redb-evict-aborts` restricts a temporary copy to `abort(0,0,15)`
  from init, including all grow, mask and trim choices. It requires just
  one reachable state. On the base it reached two and exited 150. Here
  it closed at one (29 generated, depth 1, exit 0).
* `just redb-evict-search` checks `cert` with eight workers, no cache and
  no state cap. It uses Reorder, VMAX 3, NV 3, EVICT true and cuts 0–15.
  The search closed at depth 7 with 310,558 distinct states and
  633,866,177 generated choices in 911.554 s (exit 0, `ok`, nothing
  unchecked). This is a Spock search result only. No certificate was emitted.
* `just redb-evict-controls` requires each counterexample to fail
  `refines store::main via State::as_store` as a step property.
  Spock exits 0 for a matching expected failure.
* `just redb-evict-replay` runs the redb CI fault corpus against `walk`.
  All 46 rows matched the recorded verdict, line and operation count.

| Control | Spock depth | Violation |
|---|---:|---|
| `torn.spock` | 2 | Idle crash invents (0,1) |
| `check-skips-pages.patch` | 4 | A completed check loses (0,1) |
| `evict-overwrites-primary.patch` | 3 | A versioned eviction corrupts the durable primary |

The last mutant changes only the retained versioned eviction branch of
`survivors`. A one-phase durable commit of (0,1) succeeds. A second write
of (0,1) loses power after an eviction overwrites a primary page. The
one-phase checksum fallback selects (0,0) while down. Both allowed values
are (0,1). Dropping all evictions would make this fault unreachable.
