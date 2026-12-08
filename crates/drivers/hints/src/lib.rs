//! A driver for `consensus::hints` (the main implementation) and `consensus::hints_control`
//! (the control) and `consensus::hints_v3` (the addendum's) against `specs/hints/hints.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/hints/hints.spock --model small --lang rust` (a test
//! checks it is current). Every refusal is the store's own: the driver never reads the
//! store's state to decide whether a step may happen. Both stores share the API in
//! `specs/hints/API.md`; [`Store`] names it once.

#[rustfmt::skip]
pub mod generated;

use generated::{Applied, DriverError, Observation, State};

/// `small`'s `V`: digests are integers modulo 8.
pub const MODULUS: u32 = 8;
/// `small`'s cap on `pending`.
pub const CAPACITY: usize = 2;

/// The API both implementations expose (`specs/hints/API.md`).
pub trait Store: Clone + Sized {
    fn new(modulus: u32, capacity: usize, replicas: &[u32]) -> Self;
    fn write(&mut self, lagging: usize, hash: u32);
    fn deliver(&mut self, replica: usize, hash: u32);
    fn renew_lease(&mut self);
    fn expire_lease(&mut self);
    fn pause(&mut self);
    fn resume(&mut self);
    /// `Err` carries the refusal's name.
    fn truncate_hints(&mut self) -> Result<(), String>;
    fn primary_digest(&self) -> u32;
    fn replica_digest(&self, replica: usize) -> u32;
    fn stored_hints(&self) -> usize;
    fn has_lease(&self) -> bool;
    fn is_paused(&self) -> bool;
}

macro_rules! store {
    ($t:ty) => {
        impl Store for $t {
            fn new(modulus: u32, capacity: usize, replicas: &[u32]) -> Self {
                <$t>::new(modulus, capacity, replicas)
            }
            fn write(&mut self, lagging: usize, hash: u32) {
                <$t>::write(self, lagging, hash)
            }
            fn deliver(&mut self, replica: usize, hash: u32) {
                <$t>::deliver(self, replica, hash)
            }
            fn renew_lease(&mut self) {
                <$t>::renew_lease(self)
            }
            fn expire_lease(&mut self) {
                <$t>::expire_lease(self)
            }
            fn pause(&mut self) {
                <$t>::pause(self)
            }
            fn resume(&mut self) {
                <$t>::resume(self)
            }
            fn truncate_hints(&mut self) -> Result<(), String> {
                <$t>::truncate_hints(self).map_err(|why| format!("{why:?}"))
            }
            fn primary_digest(&self) -> u32 {
                <$t>::primary_digest(self)
            }
            fn replica_digest(&self, replica: usize) -> u32 {
                <$t>::replica_digest(self, replica)
            }
            fn stored_hints(&self) -> usize {
                <$t>::stored_hints(self)
            }
            fn has_lease(&self) -> bool {
                <$t>::has_lease(self)
            }
            fn is_paused(&self) -> bool {
                <$t>::is_paused(self)
            }
        }
    };
}

store!(consensus::hints::Store);
store!(consensus::hints_control::Store);
store!(consensus::hints_v3::Store);

/// The main implementation.
pub type Main = Hints<consensus::hints::Store>;
/// The control, written from the spec alone.
pub type Control = Hints<consensus::hints_control::Store>;
/// The third implementation, from the spec, `API_v3.md` and `specs/PROMPT.md` alone: the
/// one the 3c addendum may admit.
pub type V3 = Hints<consensus::hints_v3::Store>;

#[derive(Clone)]
pub struct Hints<S: Store> {
    store: S,
    replicas: usize,
}

fn index(r: i64) -> Result<usize, DriverError> {
    usize::try_from(r).map_err(|_| DriverError::Broken(format!("r = {r}")))
}

fn hash(w: i64) -> Result<u32, DriverError> {
    u32::try_from(w).map_err(|_| DriverError::Broken(format!("w = {w}")))
}

impl<S: Store> generated::Driver for Hints<S> {
    /// As many replicas as the model's initial state has digests, each starting at its
    /// `diff` (the primary starts at 0).
    fn init(state: &State) -> Result<Self, DriverError> {
        let replicas = state
            .diff
            .0
            .values()
            .map(|&d| u32::try_from(d).map_err(|_| DriverError::Broken(format!("diff = {d}"))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Hints {
            store: S::new(MODULUS, CAPACITY, &replicas),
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

    fn truncate_hints(&mut self) -> Result<Applied, DriverError> {
        Ok(match self.store.truncate_hints() {
            Ok(()) => Applied::Took,
            Err(why) => Applied::Refused(why),
        })
    }

    /// `diff[r]` is replica r's digest less the primary's, modulo [`MODULUS`].
    fn observe(&self) -> Result<Observation, DriverError> {
        let primary = self.store.primary_digest();
        let diff = (0..self.replicas)
            .map(|r| {
                let d = (self.store.replica_digest(r) + MODULUS - primary % MODULUS) % MODULUS;
                (r as i64, i64::from(d))
            })
            .collect();
        Ok(Observation {
            diff: Some(diff),
            pending: Some(self.store.stored_hints() as i64),
            lease: Some(self.store.has_lease()),
            paused: Some(self.store.is_paused()),
        })
    }
}
