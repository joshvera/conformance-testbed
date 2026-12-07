# `consensus::hints_v3` API

Implements `specs/hints/hints.spock`, model `small` (R 4, V 8). The same signatures as
`specs/hints/API.md`, in module `consensus::hints_v3`.

```rust
#[derive(Clone, Debug)]
pub struct Store { /* private */ }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal { NoHints, NoLease, Paused, OutOfSync }

impl Store {
    pub fn new(modulus: u32, capacity: usize, replicas: &[u32]) -> Store;
    pub fn write(&mut self, lagging: usize, hash: u32);
    pub fn deliver(&mut self, replica: usize, hash: u32);
    pub fn renew_lease(&mut self);
    pub fn expire_lease(&mut self);
    pub fn pause(&mut self);
    pub fn resume(&mut self);
    /// Takes the step, or refuses and changes nothing.
    pub fn truncate_hints(&mut self) -> Result<(), Refusal>;

    pub fn primary_digest(&self) -> u32;
    pub fn replica_digest(&self, replica: usize) -> u32;
    pub fn stored_hints(&self) -> usize;
    pub fn has_lease(&self) -> bool;
    pub fn is_paused(&self) -> bool;
}
```

State mapping: `new` starts the primary at digest 0 with no hints, no lease, not paused.
`diff[r]` = `(replica_digest(r) - primary_digest()) mod modulus`; `pending` =
`stored_hints()` (`capacity` 2); `lease` = `has_lease()`; `paused` = `is_paused()`.
Actions map one to one to the methods of the same name (`renew` → `renew_lease`, `expire` →
`expire_lease`). A refusal names a `require` of `truncate_hints` that fails, in the
spec's order: `NoHints`, `NoLease`, `Paused`, `OutOfSync`.
