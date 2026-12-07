//! A driver for `consensus::ring` against `specs/ring/ring.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/ring/ring.spock --model small --lang rust` (a test
//! checks it is current). It reads the buffer through its API: the capacity, the items its
//! length says it holds, and what the last get returned.

#[rustfmt::skip]
pub mod generated;

use consensus::ring::Ring;
use generated::{Applied, DriverError, Observation, State};

#[derive(Clone, Default)]
pub struct Buffer {
    ring: Option<Ring>,
    out: i64,
}

impl generated::Driver for Buffer {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Buffer {
            ring: None,
            out: -1,
        })
    }

    fn new(&mut self, n: i64) -> Result<Applied, DriverError> {
        let n = usize::try_from(n).map_err(|_| DriverError::Broken(format!("n = {n}")))?;
        self.ring = Some(Ring::new(n));
        self.out = -1;
        Ok(Applied::Took)
    }

    fn put(&mut self, x: i64) -> Result<Applied, DriverError> {
        let Some(ring) = self.ring.as_mut() else {
            return Ok(Applied::Refused("no buffer".into()));
        };
        if !ring.put(x) {
            return Ok(Applied::Refused("the buffer is full".into()));
        }
        self.out = -1;
        Ok(Applied::Took)
    }

    fn get(&mut self) -> Result<Applied, DriverError> {
        let Some(ring) = self.ring.as_mut() else {
            return Ok(Applied::Refused("no buffer".into()));
        };
        let Some(out) = ring.get() else {
            return Ok(Applied::Refused("the buffer is empty".into()));
        };
        self.out = out;
        Ok(Applied::Took)
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            cap: Some(self.ring.as_ref().map_or(0, |r| r.capacity() as i64)),
            items: Some(self.ring.as_ref().map_or(vec![], |r| r.items())),
            out: Some(self.out),
        })
    }
}
