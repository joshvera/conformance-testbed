//! A mutable reference cell with non-atomic increments by several processes, after
//! quickcheck-state-machine's MemoryReference example (stevana/quickcheck-state-machine,
//! test/MemoryReference.hs).
//!
//! An increment runs from `incr_start` to `incr_end`. It reads the cell at its start (the
//! read a caller sees), and adds one to the cell at its end, as the source's
//! `atomicModifyIORef'` does.

use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Cell<P: Ord> {
    value: i64,
    /// Each process's increment in flight, and the value it read at its start.
    reads: BTreeMap<P, i64>,
    started: u32,
}

impl<P: Ord + Clone> Default for Cell<P> {
    fn default() -> Self {
        Cell::new()
    }
}

impl<P: Ord + Clone> Cell<P> {
    /// A cell holding 0.
    pub fn new() -> Cell<P> {
        Cell {
            value: 0,
            reads: BTreeMap::new(),
            started: 0,
        }
    }

    pub fn write(&mut self, x: i64) {
        self.value = x;
    }

    /// Starts `p`'s increment, returning what it read; None when `p` has one in flight.
    pub fn incr_start(&mut self, p: &P) -> Option<i64> {
        if self.reads.contains_key(p) {
            return None;
        }
        self.reads.insert(p.clone(), self.value);
        self.started += 1;
        Some(self.value)
    }

    /// Ends `p`'s increment; None when `p` has none in flight.
    pub fn incr_end(&mut self, p: &P) -> Option<()> {
        self.reads.remove(p)?;
        self.value += 1;
        Some(())
    }

    pub fn value(&self) -> i64 {
        self.value
    }

    /// The processes with an increment in flight.
    pub fn in_flight(&self) -> impl Iterator<Item = &P> {
        self.reads.keys()
    }

    /// How many increments started.
    pub fn started(&self) -> u32 {
        self.started
    }
}
