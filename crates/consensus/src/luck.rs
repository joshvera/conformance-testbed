//! Seeded luck for in-process systems on a virtual clock: a xorshift generator, so a run is
//! the same for the same seed.

/// A xorshift state.
#[derive(Clone, Debug)]
pub struct Luck(u64);

impl Luck {
    pub fn new(seed: u64) -> Luck {
        Luck(seed | 1)
    }

    /// True one time in `n`.
    pub fn one_in(&mut self, n: u64) -> bool {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.is_multiple_of(n)
    }
}
