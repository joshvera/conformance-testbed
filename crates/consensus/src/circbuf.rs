//! A bounded FIFO buffer as a ring, after quickcheck-state-machine's CircularBuffer
//! example (stevana/quickcheck-state-machine, test/CircularBuffer.hs).
//!
//! A buffer of capacity n is a ring of n + 1 cells: `top` is where the next value goes and
//! `bot` where the next one comes from, so the ring is empty when they meet and is never
//! full. Its length is their distance around the ring.

#[derive(Clone, Debug)]
pub struct Buffer {
    top: i64,
    bot: i64,
    cells: Vec<i64>,
}

impl Buffer {
    /// An empty buffer that holds `capacity` values.
    pub fn new(capacity: usize) -> Buffer {
        Buffer {
            top: 0,
            bot: 0,
            cells: vec![0; capacity + 1],
        }
    }

    fn size(&self) -> i64 {
        self.cells.len() as i64
    }

    /// Adds `x` at the back. The caller must not put into a full buffer.
    pub fn put(&mut self, x: i64) {
        self.cells[self.top as usize] = x;
        self.top = (self.top + 1) % self.size();
    }

    /// Takes the value at the front. The caller must not get from an empty buffer.
    pub fn get(&mut self) -> i64 {
        let y = self.cells[self.bot as usize];
        self.bot = (self.bot + 1) % self.size();
        y
    }

    /// How many values the buffer holds.
    pub fn len(&self) -> i64 {
        (self.top - self.bot).rem_euclid(self.size())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The values held, front first, as far as `len` says there are any.
    pub fn contents(&self) -> Vec<i64> {
        (0..self.len().max(0))
            .map(|k| self.cells[((self.bot + k) % self.size()) as usize])
            .collect()
    }
}
