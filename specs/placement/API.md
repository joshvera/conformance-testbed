# `consensus::placement` API

Implements `specs/placement/placement.spock`, model `small` (K 6, GENS 2).

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal { Unbalanced, MovesInFlight, Draining, NoCredits }

#[derive(Clone, Debug)]
pub struct Placement { /* private */ }

impl Placement {
    /// `nodes[s]` is shard s's node (a permutation of 0..nodes.len()); no moves in flight,
    /// not draining, 0 credits, generation 0. `gens` is GENS.
    pub fn new(nodes: &[u32], gens: u32) -> Placement;
    pub fn migrate(&mut self, i: usize, j: usize);
    pub fn begin_move(&mut self);
    pub fn end_move(&mut self);
    pub fn drain(&mut self);
    pub fn undrain(&mut self);
    pub fn refill(&mut self);
    pub fn charge(&mut self);
    /// Takes the step, or refuses and changes nothing.
    pub fn rebalance(&mut self) -> Result<(), Refusal>;

    pub fn node_of(&self, shard: usize) -> u32;
    pub fn moves_in_flight(&self) -> u32;
    pub fn is_draining(&self) -> bool;
    pub fn credits(&self) -> u32;
    pub fn generation(&self) -> u32;
}
```

State mapping: `place[s]` = `node_of(s)`; `inflight` = `moves_in_flight()`; `draining` =
`is_draining()`; `credits` = `credits()`; `gen` = `generation()`. Actions map one to one
to the methods of the same name. A refusal names the first `require` of `rebalance` that
fails, in the spec's order: `Unbalanced`, `MovesInFlight`, `Draining`, `NoCredits`.
