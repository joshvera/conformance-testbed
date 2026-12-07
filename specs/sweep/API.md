# `consensus::sweep` API

Implements `specs/sweep/sweep.spock`, model `small` (R 4, V 8, EPOCHS 2).

```rust
#[derive(Clone, Debug)]
pub struct Store { /* private */ }

impl Store {
    /// A primary with digest 0, one replica per entry of `replicas` (its digest), no
    /// stored hints, epoch 0, no lease, not paused.
    pub fn new(modulus: u32, capacity: usize, epochs: u32, replicas: &[u32]) -> Store;
    pub fn write(&mut self, lagging: usize, hash: u32);
    pub fn deliver(&mut self, replica: usize, hash: u32);
    pub fn sweep(&mut self);
    pub fn renew_lease(&mut self);
    pub fn expire_lease(&mut self);
    pub fn pause(&mut self);
    pub fn resume(&mut self);

    pub fn primary_digest(&self) -> u32;
    pub fn replica_digest(&self, replica: usize) -> u32;
    pub fn stored_hints(&self) -> usize;
    pub fn epoch(&self) -> u32;
    pub fn has_lease(&self) -> bool;
    pub fn is_paused(&self) -> bool;
}
```

State mapping: `diff[r]` = `(replica_digest(r) - primary_digest()) mod modulus`;
`pending` = `stored_hints()` (`capacity` 2); `epoch` = `epoch()`; `lease` =
`has_lease()`; `paused` = `is_paused()`. Actions map one to one to the methods of the
same name (`renew` → `renew_lease`, `expire` → `expire_lease`).
