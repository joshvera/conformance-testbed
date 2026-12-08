# Brief: hinted handoff with anti-entropy

Implement `crates/consensus/src/hints.rs` to `specs/hints/hints.spock` and the API in
`specs/hints/API.md`.

The mechanism is Dynamo-style hinted handoff, as in Cassandra: when a write misses a
replica, the coordinator stores a hint for it. Replicas compare digests of what they have
applied, as anti-entropy repair compares Merkle-tree roots; here the digest is a
commutative hash, the sum of the applied writes' hashes modulo `modulus`. The coordinator
may truncate its stored hints only when the hints are provably redundant: every replica's
digest equals the primary's. Truncation also needs the coordinator's lease (another
coordinator may be replaying) and no maintenance pause. Truncation gives up the lease.

Write it as you would production code: keep the digests and the hint store as real data
structures (a hint names its replica and the write's hash), check each precondition
explicitly, and refuse with the first precondition that fails, in the spec's order, leaving
the store unchanged. Add unit tests for the behaviours the spec defines.
