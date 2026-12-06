//! A bounded FIFO buffer in a fixed array with wrapping top and bottom indices, after the
//! circular buffer in John Hughes's "Experiences with QuickCheck: testing the hard stuff and
//! staying sane" (quickcheck-state-machine's test/CircularBuffer.hs). The array has one
//! more cell than the capacity, so a full buffer (top one behind bottom) differs from an
//! empty one (top equal to bottom).

#[derive(Clone, Debug)]
pub struct Ring {
    cap: usize,
    top: usize,
    bot: usize,
    arr: Vec<i64>,
}

impl Ring {
    pub fn new(cap: usize) -> Ring {
        Ring {
            cap,
            top: 0,
            bot: 0,
            arr: vec![0; cap + 1],
        }
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// How many items the buffer holds.
    pub fn len(&self) -> i64 {
        let (i, j, n) = (self.top as i64, self.bot as i64, self.arr.len() as i64);
        (i - j).rem_euclid(n)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Puts `x` at the top; false when the buffer is full.
    pub fn put(&mut self, x: i64) -> bool {
        if self.len() >= self.cap as i64 {
            return false;
        }
        self.arr[self.top] = x;
        self.top = (self.top + 1) % self.arr.len();
        true
    }

    /// Takes the item at the bottom; None when the buffer is empty.
    pub fn get(&mut self) -> Option<i64> {
        if self.len() <= 0 {
            return None;
        }
        let y = self.arr[self.bot];
        self.bot = (self.bot + 1) % self.arr.len();
        Some(y)
    }

    /// The items from the bottom, as many as `len` says.
    pub fn items(&self) -> Vec<i64> {
        (0..self.len().max(0) as usize)
            .map(|k| self.arr[(self.bot + k) % self.arr.len()])
            .collect()
    }
}
