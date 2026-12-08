//! Defragmenter for a K-slot extent map; implements `specs/defrag/defrag.spock`.
//!
//! The map holds a permutation of the blocks `0..K`. `relocate` swaps two slots and
//! bumps the saturating dirty count. `checkpoint` advances the run number (modulo
//! `runs`) and clears the dirty count only when every block sits in its home slot and
//! the map is not frozen; otherwise it changes nothing.

#[derive(Clone, Debug)]
pub struct ExtentMap {
    slots: Vec<u32>,
    dirty: u32,
    dirty_cap: u32,
    run: u32,
    runs: u32,
    frozen: bool,
}

impl ExtentMap {
    /// `slots[i]` is the block in slot i (a permutation of 0..slots.len()); dirty 0,
    /// run 0, not frozen.
    ///
    /// # Panics
    /// If `slots` is not a permutation of `0..slots.len()` or `runs` is 0.
    pub fn new(slots: &[u32], dirty_cap: u32, runs: u32) -> ExtentMap {
        assert!(runs > 0, "runs must be positive");
        let mut seen = vec![false; slots.len()];
        for &b in slots {
            let b = b as usize;
            assert!(b < slots.len() && !seen[b], "slots must be a permutation of 0..len");
            seen[b] = true;
        }
        ExtentMap { slots: slots.to_vec(), dirty: 0, dirty_cap, run: 0, runs, frozen: false }
    }

    /// Swaps slots `i` and `j` and increments the dirty count, saturating at `dirty_cap`.
    ///
    /// # Panics
    /// If `i` or `j` is out of range.
    pub fn relocate(&mut self, i: usize, j: usize) {
        self.slots.swap(i, j);
        if self.dirty < self.dirty_cap {
            self.dirty += 1;
        } else {
            self.dirty = self.dirty_cap;
        }
    }

    /// Writes a sorted-run marker if the map is sorted and not frozen; else a no-op.
    pub fn checkpoint(&mut self) {
        if !self.frozen && self.is_sorted() {
            self.dirty = 0;
            self.run = if self.run + 1 < self.runs { self.run + 1 } else { 0 };
        }
    }

    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    pub fn thaw(&mut self) {
        self.frozen = false;
    }

    pub fn block_at(&self, slot: usize) -> u32 {
        self.slots[slot]
    }

    pub fn dirty(&self) -> u32 {
        self.dirty
    }

    pub fn run(&self) -> u32 {
        self.run
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    fn is_sorted(&self) -> bool {
        self.slots.iter().enumerate().all(|(i, &b)| b as usize == i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: u32 = 7;
    const DIRTY: u32 = 3;
    const RUNS: u32 = 3;

    /// Model `small` initial state: slot i holds K - 1 - i.
    fn init() -> ExtentMap {
        let slots: Vec<u32> = (0..K).map(|i| K - 1 - i).collect();
        ExtentMap::new(&slots, DIRTY, RUNS)
    }

    fn sorted() -> ExtentMap {
        let slots: Vec<u32> = (0..K).collect();
        ExtentMap::new(&slots, DIRTY, RUNS)
    }

    fn is_permutation(m: &ExtentMap) -> bool {
        let mut seen = vec![false; K as usize];
        (0..K as usize).all(|i| {
            let b = m.block_at(i) as usize;
            b < seen.len() && !std::mem::replace(&mut seen[b], true)
        })
    }

    #[test]
    fn init_state() {
        let m = init();
        for i in 0..K as usize {
            assert_eq!(m.block_at(i), K - 1 - i as u32);
        }
        assert_eq!((m.dirty(), m.run(), m.is_frozen()), (0, 0, false));
    }

    #[test]
    #[should_panic]
    fn new_rejects_non_permutation() {
        ExtentMap::new(&[0, 0, 1], DIRTY, RUNS);
    }

    #[test]
    #[should_panic]
    fn new_rejects_zero_runs() {
        ExtentMap::new(&[0], DIRTY, 0);
    }

    #[test]
    fn relocate_swaps_and_saturates_dirty() {
        let mut m = init();
        m.relocate(0, 6);
        assert_eq!((m.block_at(0), m.block_at(6)), (0, 6));
        assert_eq!(m.dirty(), 1);
        for _ in 0..10 {
            m.relocate(1, 2);
        }
        assert_eq!(m.dirty(), DIRTY);
    }

    #[test]
    fn relocate_same_slot_is_identity_but_dirties() {
        let mut m = init();
        m.relocate(3, 3);
        assert_eq!(m.block_at(3), 3);
        assert_eq!(m.dirty(), 1);
    }

    #[test]
    fn checkpoint_unsorted_is_noop() {
        let mut m = init();
        m.relocate(0, 1);
        m.checkpoint();
        assert_eq!((m.dirty(), m.run()), (1, 0));
    }

    #[test]
    fn checkpoint_frozen_is_noop() {
        let mut m = sorted();
        m.relocate(0, 0);
        m.freeze();
        m.checkpoint();
        assert_eq!((m.dirty(), m.run(), m.is_frozen()), (1, 0, true));
        m.thaw();
        assert!(!m.is_frozen());
        m.checkpoint();
        assert_eq!((m.dirty(), m.run()), (0, 1));
    }

    #[test]
    fn checkpoint_sorts_from_init_and_wraps_run() {
        let mut m = init();
        for i in 0..(K as usize) / 2 {
            m.relocate(i, K as usize - 1 - i);
        }
        assert_eq!(m.dirty(), DIRTY);
        let runs: Vec<u32> = (0..4)
            .map(|_| {
                m.checkpoint();
                m.run()
            })
            .collect();
        assert_eq!(runs, vec![1, 2, 0, 1]);
        assert_eq!(m.dirty(), 0);
    }

    /// Deterministic random walk over `next`, checking the `permutation` invariant and
    /// the dirty/run bounds after every step.
    #[test]
    fn random_walk_preserves_invariants() {
        let mut m = init();
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut rnd = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        for _ in 0..10_000 {
            match rnd(4) {
                0 => {
                    let (i, j) = (rnd(K as u64) as usize, rnd(K as u64) as usize);
                    m.relocate(i, j);
                }
                1 => m.checkpoint(),
                2 => m.freeze(),
                _ => m.thaw(),
            }
            assert!(is_permutation(&m));
            assert!(m.dirty() <= DIRTY);
            assert!(m.run() < RUNS);
        }
    }
}
