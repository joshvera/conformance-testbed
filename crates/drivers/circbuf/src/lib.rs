//! A driver for `consensus::circbuf` against `specs/circbuf/circbuf.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/circbuf/circbuf.spock --model small --lang rust` (a
//! test checks it is current). The driver plays the client, and keeps the client's side of
//! the contract: one `new`, no `put` into a full buffer and no `get` from an empty one. It
//! counts what it put and got for that, and never reads the buffer's own length to decide.

#[rustfmt::skip]
pub mod generated;

use consensus::circbuf::Buffer;
use generated::{Observation, State};

#[derive(Clone)]
pub struct Circbuf {
    buffer: Option<Buffer>,
    cap: usize,
    held: usize,
}

impl generated::Driver for Circbuf {
    type Error = String;

    fn init(_: &State) -> Result<Self, String> {
        Ok(Circbuf {
            buffer: None,
            cap: 0,
            held: 0,
        })
    }

    fn new(&mut self, n: i64) -> Result<(), String> {
        if self.buffer.is_some() {
            return Err("the buffer exists already".to_string());
        }
        let n = usize::try_from(n).map_err(|_| format!("n = {n}"))?;
        if n == 0 {
            return Err("a buffer holds at least one value".to_string());
        }
        self.buffer = Some(Buffer::new(n));
        self.cap = n;
        Ok(())
    }

    fn put(&mut self, x: i64) -> Result<(), String> {
        let buffer = self.buffer.as_mut().ok_or("no buffer yet")?;
        if self.held == self.cap {
            return Err("the buffer is full".to_string());
        }
        buffer.put(x);
        self.held += 1;
        Ok(())
    }

    fn get(&mut self) -> Result<(), String> {
        let buffer = self.buffer.as_mut().ok_or("no buffer yet")?;
        if self.held == 0 {
            return Err("the buffer is empty".to_string());
        }
        buffer.get();
        self.held -= 1;
        Ok(())
    }

    fn observe(&self) -> Observation {
        Observation {
            cap: Some(self.cap as i64),
            contents: Some(
                self.buffer
                    .as_ref()
                    .map(Buffer::contents)
                    .unwrap_or_default(),
            ),
            len: Some(self.buffer.as_ref().map_or(0, Buffer::len)),
        }
    }
}
