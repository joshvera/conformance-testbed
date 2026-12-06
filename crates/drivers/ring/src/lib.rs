//! A driver for `consensus::ring` against `specs/ring/ring.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/ring/ring.spock --model small --lang rust` (a test
//! checks it is current). It reads the buffer through its API: the capacity, the items its
//! length says it holds, and what the last get returned.

#[rustfmt::skip]
pub mod generated;

use consensus::ring::Ring;
use generated::{Observation, State};

#[derive(Clone, Default)]
pub struct Buffer {
    ring: Option<Ring>,
    out: i64,
}

impl generated::Driver for Buffer {
    type Error = String;

    fn init(_: &State) -> Result<Self, String> {
        Ok(Buffer {
            ring: None,
            out: -1,
        })
    }

    fn new(&mut self, n: i64) -> Result<(), String> {
        self.ring = Some(Ring::new(
            usize::try_from(n).map_err(|_| format!("n = {n}"))?,
        ));
        self.out = -1;
        Ok(())
    }

    fn put(&mut self, x: i64) -> Result<(), String> {
        let ring = self.ring.as_mut().ok_or("no buffer")?;
        if !ring.put(x) {
            return Err("the buffer is full".into());
        }
        self.out = -1;
        Ok(())
    }

    fn get(&mut self) -> Result<(), String> {
        let ring = self.ring.as_mut().ok_or("no buffer")?;
        self.out = ring.get().ok_or("the buffer is empty")?;
        Ok(())
    }

    fn observe(&self) -> Observation {
        Observation {
            cap: Some(self.ring.as_ref().map_or(0, |r| r.capacity() as i64)),
            items: Some(self.ring.as_ref().map_or(vec![], |r| r.items())),
            out: Some(self.out),
        }
    }
}
