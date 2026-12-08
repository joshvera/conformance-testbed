# Gate 1: what `spock trace` blames on two-lane logs (flaky-target DESIGN.md rev 6, section 7)

spock e6d85be (test-generation), `spec` = `../tally.spock`, model `two_keys`. Hand-written
lock-step logs (`*-l1`, `*-l2`, barrier in `*-last`), run as

    spock trace ../tally.spock --model two_keys --log l1=X-l1 --log l2=X-l2 --log last=X-last --json

| case | rounds | `outcome` blames | `differences` | `frontier` blocked heads | simulator's signature |
|---|---|---|---|---|---|
| `lost` | r1: `incr(A)` / `incr(A)`, both show 1 | l2:2 (`incr`) | yes, `v[A]` seen 1, spec 2 | cut (2,1): l2; cut (1,2): l1 (both `incr`) | `incr` |
| `sum` | r1: `incr(A)` dropped / `incr(B)`; r2: `sum` shows A=0 / `incr(A)` shows 1 | l1:3 (`sum`) | yes, `v` | cut (2,2): l1, l2 (`sum`, `incr`) | `mixed` |
| `move` | r1 as `sum`; r2: `move(A,B)` / `sum` shows A=0 | l1:3 (`move`) | yes, `v[A]` | cut (2,2): l1, l2 (`move`, `sum`) | `mixed` |

With the lanes' files swapped (`s-*` in the run, not kept), `outcome` blames l1:3 again,
which is now the other action: the one line `outcome` names is the first stuck head, in log
order, of the first cut of the furthest layer (`spock_engine/src/trace/logs.rs`, `breadth`),
so it depends on which lane is called `l1`.

**Finding.** A multi-log divergence reports `differences`. `outcome.line` does not match
section 3's assumption when two concurrent lines both mismatch; the set of blocked heads over
`frontier` does. `judge_check.py` compares the simulator's `judge` (every serial order of a
round blames its first mismatching line) with a breadth search over the round that collects
the blocked heads of the furthest cuts, for every model state, every one- and two-line round
and every shown value: 51,072 cases, 0 disagree. So the simulator stays as it is, and the
lane signature reads its action from `frontier` (one action over every blocked head, else
`mixed`; `last` blocked is `barrier`), not from `outcome.line`.

    python3 -I judge_check.py /path/to/flaky-target/sim
