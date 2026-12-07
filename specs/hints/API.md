# `consensus::hints` API

Every implementation of `specs/hints/hints.spock` exposes this API, so one driver serves
them all. Digests are integers modulo `modulus`; a hash is in `1..modulus`.

```rust
#[derive(Clone, Debug)]
pub struct Store { /* private */ }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal { NoHints, NoLease, Paused, OutOfSync }

impl Store {
    /// A primary with digest 0 and one replica per entry of `replicas` (its digest), no
    /// stored hints, no lease, not paused. The hint store holds at most `capacity` hints.
    pub fn new(modulus: u32, capacity: usize, replicas: &[u32]) -> Store;
    /// A write with hash `hash` reaches the primary and every replica except `lagging`;
    /// a hint for `lagging` is stored unless the hint store is full.
    pub fn write(&mut self, lagging: usize, hash: u32);
    /// Replica `replica` applies a write with hash `hash` (a read repair or a stray write).
    /// Stored hints are unchanged.
    pub fn deliver(&mut self, replica: usize, hash: u32);
    pub fn renew_lease(&mut self);
    pub fn expire_lease(&mut self);
    pub fn pause(&mut self);
    pub fn resume(&mut self);
    /// Drops every stored hint and gives up the lease, or refuses and changes nothing.
    pub fn truncate_hints(&mut self) -> Result<(), Refusal>;

    pub fn primary_digest(&self) -> u32;
    pub fn replica_digest(&self, replica: usize) -> u32;
    pub fn stored_hints(&self) -> usize;
    pub fn has_lease(&self) -> bool;
    pub fn is_paused(&self) -> bool;
}
```

The model's `diff[r]` is `(replica_digest(r) - primary_digest()) mod modulus`; its
`pending` is `stored_hints()`, with `capacity` 2.
