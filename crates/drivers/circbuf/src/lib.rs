//! A driver for `consensus::circbuf` against `specs/circbuf/circbuf.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/circbuf/circbuf.spock --model small --lang rust` (a
//! test checks it is current). The driver plays the client, and keeps the client's side of
//! the contract: one `new`, no `put` into a full buffer and no `get` from an empty one. It
//! counts what it put and got for that, and never reads the buffer's own length to decide.

#[rustfmt::skip]
pub mod generated;

use consensus::circbuf::Buffer;
use generated::{Applied, DriverError, Observation, State};

#[derive(Clone)]
pub struct Circbuf {
    buffer: Option<Buffer>,
    cap: usize,
    held: usize,
}

impl generated::Driver for Circbuf {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Circbuf {
            buffer: None,
            cap: 0,
            held: 0,
        })
    }

    fn new(&mut self, n: i64) -> Result<Applied, DriverError> {
        if self.buffer.is_some() {
            return Ok(Applied::Refused("the buffer exists already".into()));
        }
        let n = usize::try_from(n).map_err(|_| DriverError::Broken(format!("n = {n}")))?;
        if n == 0 {
            return Ok(Applied::Refused("a buffer holds at least one value".into()));
        }
        self.buffer = Some(Buffer::new(n));
        self.cap = n;
        Ok(Applied::Took)
    }

    fn put(&mut self, x: i64) -> Result<Applied, DriverError> {
        let Some(buffer) = self.buffer.as_mut() else {
            return Ok(Applied::Refused("no buffer yet".into()));
        };
        if self.held == self.cap {
            return Ok(Applied::Refused("the buffer is full".into()));
        }
        buffer.put(x);
        self.held += 1;
        Ok(Applied::Took)
    }

    fn get(&mut self) -> Result<Applied, DriverError> {
        let Some(buffer) = self.buffer.as_mut() else {
            return Ok(Applied::Refused("no buffer yet".into()));
        };
        if self.held == 0 {
            return Ok(Applied::Refused("the buffer is empty".into()));
        }
        buffer.get();
        self.held -= 1;
        Ok(Applied::Took)
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            cap: Some(self.cap as i64),
            contents: Some(
                self.buffer
                    .as_ref()
                    .map(Buffer::contents)
                    .unwrap_or_default(),
            ),
            len: Some(self.buffer.as_ref().map_or(0, Buffer::len)),
        })
    }
}
