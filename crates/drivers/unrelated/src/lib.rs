//! A driver for `consensus::unrelated` against `specs/unrelated/unrelated.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/unrelated/unrelated.spock --model small --lang rust`
//! (a test checks it is current).

#[rustfmt::skip]
pub mod generated;

use consensus::unrelated::Calls;
use generated::{Applied, DriverError, Observation, State};

#[derive(Clone)]
pub struct Unrelated(Calls);

impl generated::Driver for Unrelated {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Unrelated(Calls::default()))
    }

    fn add_a(&mut self, a: i64) -> Result<Applied, DriverError> {
        self.0.add_a(a);
        Ok(Applied::Took)
    }

    fn f(&mut self, v: i64) -> Result<Applied, DriverError> {
        Ok(match self.0.f(v) {
            Some(_) => Applied::Took,
            None => Applied::Refused(format!("{v} isn't in the bundle")),
        })
    }

    fn unrelated(&mut self, value: i64) -> Result<Applied, DriverError> {
        Ok(match self.0.unrelated(value) {
            Some(_) => Applied::Took,
            None => Applied::Refused("nothing was added".into()),
        })
    }

    fn check(&mut self) -> Result<Applied, DriverError> {
        Ok(match self.0.check() {
            Ok(()) => Applied::Took,
            Err(why) => Applied::Refused(why),
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            added: Some(self.0.added().clone()),
            called_f: Some(self.0.called_f()),
            called_unrelated: Some(self.0.called_unrelated()),
        })
    }
}
