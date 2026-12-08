//! A driver for `consensus::sweep` against `specs/sweep/sweep.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/sweep/sweep.spock --model small --lang rust` (a test
//! checks it is current).

#[rustfmt::skip]
pub mod generated;

use consensus::sweep::Store;
use generated::{Applied, DriverError, Observation, State};

/// `small`'s `V`.
pub const MODULUS: u32 = 8;
/// `small`'s cap on `pending`.
pub const CAPACITY: usize = 2;
/// `small`'s `EPOCHS`.
pub const EPOCHS: u32 = 2;

#[derive(Clone)]
pub struct Sweep {
    store: Store,
    replicas: usize,
}

fn index(r: i64) -> Result<usize, DriverError> {
    usize::try_from(r).map_err(|_| DriverError::Broken(format!("r = {r}")))
}

fn hash(w: i64) -> Result<u32, DriverError> {
    u32::try_from(w).map_err(|_| DriverError::Broken(format!("w = {w}")))
}

impl generated::Driver for Sweep {
    /// As many replicas as the initial state has digests, each at its `diff`.
    fn init(state: &State) -> Result<Self, DriverError> {
        let replicas = state
            .diff
            .0
            .values()
            .map(|&d| u32::try_from(d).map_err(|_| DriverError::Broken(format!("diff = {d}"))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Sweep {
            store: Store::new(MODULUS, CAPACITY, EPOCHS, &replicas),
            replicas: replicas.len(),
        })
    }

    fn write(&mut self, r: i64, w: i64) -> Result<Applied, DriverError> {
        self.store.write(index(r)?, hash(w)?);
        Ok(Applied::Took)
    }

    fn deliver(&mut self, r: i64, w: i64) -> Result<Applied, DriverError> {
        self.store.deliver(index(r)?, hash(w)?);
        Ok(Applied::Took)
    }

    fn sweep(&mut self) -> Result<Applied, DriverError> {
        self.store.sweep();
        Ok(Applied::Took)
    }

    fn renew(&mut self) -> Result<Applied, DriverError> {
        self.store.renew_lease();
        Ok(Applied::Took)
    }

    fn expire(&mut self) -> Result<Applied, DriverError> {
        self.store.expire_lease();
        Ok(Applied::Took)
    }

    fn pause(&mut self) -> Result<Applied, DriverError> {
        self.store.pause();
        Ok(Applied::Took)
    }

    fn resume(&mut self) -> Result<Applied, DriverError> {
        self.store.resume();
        Ok(Applied::Took)
    }

    /// `diff[r]` is replica r's digest less the primary's, modulo [`MODULUS`].
    fn observe(&self) -> Result<Observation, DriverError> {
        let primary = self.store.primary_digest() % MODULUS;
        let diff = (0..self.replicas)
            .map(|r| {
                let d = (self.store.replica_digest(r) % MODULUS + MODULUS - primary) % MODULUS;
                (r as i64, i64::from(d))
            })
            .collect();
        Ok(Observation {
            diff: Some(diff),
            pending: Some(self.store.stored_hints() as i64),
            lease: Some(self.store.has_lease()),
            paused: Some(self.store.is_paused()),
            epoch: Some(i64::from(self.store.epoch())),
        })
    }
}
