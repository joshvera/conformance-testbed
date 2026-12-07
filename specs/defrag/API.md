# `consensus::defrag` API

Implements `specs/defrag/defrag.spock`, model `small` (K 7, DIRTY 3, RUNS 3).

```rust
#[derive(Clone, Debug)]
pub struct ExtentMap { /* private */ }

impl ExtentMap {
    /// `slots[i]` is the block in slot i (a permutation of 0..slots.len()); dirty 0,
    /// run 0, not frozen.
    pub fn new(slots: &[u32], dirty_cap: u32, runs: u32) -> ExtentMap;
    pub fn relocate(&mut self, i: usize, j: usize);
    pub fn checkpoint(&mut self);
    pub fn freeze(&mut self);
    pub fn thaw(&mut self);

    pub fn block_at(&self, slot: usize) -> u32;
    pub fn dirty(&self) -> u32;
    pub fn run(&self) -> u32;
    pub fn is_frozen(&self) -> bool;
}
```

State mapping: `slots[i]` = `block_at(i)`; `dirty` = `dirty()` (`dirty_cap` = DIRTY);
`run` = `run()` (`runs` = RUNS); `frozen` = `is_frozen()`. Actions map one to one to the
methods of the same name.
