//! A driver for `consensus::admit` against `specs/admit/admit.spock`'s `deep`, written from
//! the spec and `specs/admit/API.md` before the implementation existed.
//!
//! `generated.rs` is `spock types specs/admit/admit.spock --model deep --lang rust` (a test
//! checks it is current). Every refusal is the implementation's own.

#[rustfmt::skip]
pub mod generated;

use consensus::admit::{Admission, Limits, Mode as M, Refusal};
use generated::{Applied, Breaker, DriverError, Mode, Observation, State};

/// `deep`'s constants.
pub const LIMITS: Limits = Limits {
    bucket: 2,
    fails: 6,
    cool: 4,
    probes: 6,
};

#[derive(Clone)]
pub struct Admit {
    admission: Admission,
    backends: usize,
}

fn backend(b: i64) -> Result<usize, DriverError> {
    usize::try_from(b).map_err(|_| DriverError::Broken(format!("b = {b}")))
}

fn applied(r: Result<(), Refusal>) -> Applied {
    match r {
        Ok(()) => Applied::Took,
        Err(why) => Applied::Refused(format!("{why:?}")),
    }
}

fn model_mode(m: M) -> Mode {
    match m {
        M::Closed => Mode::Closed,
        M::Open => Mode::Open,
        M::HalfOpen => Mode::HalfOpen,
    }
}

impl generated::Driver for Admit {
    /// As many backends as the initial state has breakers.
    fn init(state: &State) -> Result<Self, DriverError> {
        let backends = state.breakers.0.len();
        Ok(Admit {
            admission: Admission::new(LIMITS, backends),
            backends,
        })
    }

    fn tick(&mut self) -> Result<Applied, DriverError> {
        self.admission.tick();
        Ok(Applied::Took)
    }

    fn call_ok(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.admission.call_ok(backend(b)?)))
    }

    fn call_fail(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.admission.call_fail(backend(b)?)))
    }

    fn probe_ok(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.admission.probe_ok(backend(b)?)))
    }

    fn probe_fail(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.admission.probe_fail(backend(b)?)))
    }

    fn hedge(&mut self) -> Result<Applied, DriverError> {
        Ok(applied(self.admission.hedge()))
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            tokens: Some(i64::from(self.admission.tokens())),
            breakers: Some(
                (0..self.backends)
                    .map(|b| {
                        (
                            b as i64,
                            Breaker {
                                mode: model_mode(self.admission.mode(b)),
                                count: i64::from(self.admission.count(b)),
                            },
                        )
                    })
                    .collect(),
            ),
        })
    }
}
