//! A driver for `consensus::locks` against `specs/locks/locks.spock`'s `small` and `deep`.
//!
//! `generated.rs` is `spock types specs/locks/locks.spock --model small --lang rust` (a test
//! checks it is current). Every refusal is the manager's own: the driver never reads the
//! manager's state to decide whether a step may happen.

#[rustfmt::skip]
pub mod generated;

use consensus::locks::{Manager, Mode as M, Refusal};
use generated::{Applied, DriverError, Lock, Map, Mode, Observation, Req, State};

#[derive(Clone)]
pub struct Locks {
    manager: Manager,
    resources: usize,
}

fn index(r: i64) -> Result<usize, DriverError> {
    usize::try_from(r).map_err(|_| DriverError::Broken(format!("r = {r}")))
}

fn txn(t: i64) -> Result<u32, DriverError> {
    u32::try_from(t).map_err(|_| DriverError::Broken(format!("t = {t}")))
}

fn mode(m: &Mode) -> M {
    match m {
        Mode::S => M::Shared,
        Mode::X => M::Exclusive,
    }
}

fn model_mode(m: M) -> Mode {
    match m {
        M::Shared => Mode::S,
        M::Exclusive => Mode::X,
    }
}

fn applied<T>(r: Result<T, Refusal>) -> Applied {
    match r {
        Ok(_) => Applied::Took,
        Err(why) => Applied::Refused(format!("{why:?}")),
    }
}

impl generated::Driver for Locks {
    /// As many resources as the model's initial state has locks (`R`).
    fn init(state: &State) -> Result<Self, DriverError> {
        let resources = state.locks.0.len();
        Ok(Locks {
            manager: Manager::new(resources),
            resources,
        })
    }

    fn lock(&mut self, t: i64, r: i64, m: Mode) -> Result<Applied, DriverError> {
        Ok(applied(self.manager.lock(txn(t)?, index(r)?, mode(&m))))
    }

    fn try_lock(&mut self, t: i64, r: i64, m: Mode) -> Result<Applied, DriverError> {
        Ok(applied(self.manager.try_lock(txn(t)?, index(r)?, mode(&m))))
    }

    fn upgrade(&mut self, t: i64, r: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.manager.upgrade(txn(t)?, index(r)?)))
    }

    fn commit(&mut self, t: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.manager.commit(txn(t)?)))
    }

    fn break_deadlock(&mut self, t: i64) -> Result<Applied, DriverError> {
        Ok(applied(self.manager.break_deadlock(txn(t)?)))
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let locks = (0..self.resources)
            .map(|r| {
                let l = self.manager.lock_state(r);
                let held: Map<i64, Mode> = l
                    .holders()
                    .iter()
                    .map(|(&t, &m)| (t as i64, model_mode(m)))
                    .collect();
                let queue = l
                    .queue()
                    .map(|&(t, m)| Req {
                        txn: t as i64,
                        mode: model_mode(m),
                    })
                    .collect();
                (r as i64, Lock { held, queue })
            })
            .collect();
        Ok(Observation { locks: Some(locks) })
    }
}
