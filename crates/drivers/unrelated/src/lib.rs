//! A driver for `consensus::unrelated` against `specs/unrelated/unrelated.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/unrelated/unrelated.spock --model small --lang rust`
//! (a test checks it is current).

#[rustfmt::skip]
pub mod generated;

use consensus::unrelated::Calls;
use generated::{Observation, State};

#[derive(Clone)]
pub struct Unrelated(Calls);

impl generated::Driver for Unrelated {
    type Error = String;

    fn init(_: &State) -> Result<Self, String> {
        Ok(Unrelated(Calls::default()))
    }

    fn add_a(&mut self, a: i64) -> Result<(), String> {
        self.0.add_a(a);
        Ok(())
    }

    fn f(&mut self, v: i64) -> Result<(), String> {
        self.0
            .f(v)
            .ok_or_else(|| format!("{v} isn't in the bundle"))
    }

    fn unrelated(&mut self, value: i64) -> Result<(), String> {
        self.0
            .unrelated(value)
            .ok_or_else(|| "nothing was added".to_string())
    }

    fn check(&mut self) -> Result<(), String> {
        self.0.check()
    }

    fn observe(&self) -> Observation {
        Observation {
            added: Some(self.0.added().clone()),
            called_f: Some(self.0.called_f()),
            called_unrelated: Some(self.0.called_unrelated()),
        }
    }
}
