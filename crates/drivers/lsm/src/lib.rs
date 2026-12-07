//! A driver for `consensus::lsm` against `specs/lsm/lsm.spock`'s `small` (MEM_CAP 2,
//! L0_CAP 1).
//!
//! `generated.rs` is `spock types specs/lsm/lsm.spock --model small --lang rust` (a test
//! checks it is current). The store's refusals are its own. The model's `read` is what the
//! last step's read returned, so the driver keeps it and clears it on every other step.

#[rustfmt::skip]
pub mod generated;

use consensus::lsm::{Entry as E, Refusal, Run as R, Store};
use generated::{
    Applied, DriverError, Entry, Key, Map, Observation, SpockOption, State, Val, Version,
};

const MEM_CAP: usize = 2;
const L0_CAP: usize = 1;
const KEYS: [Key; 2] = [Key::K1, Key::K2];

#[derive(Clone)]
pub struct Lsm {
    store: Store,
    read: Option<Option<u8>>,
}

fn key(k: &Key) -> u8 {
    KEYS.iter()
        .position(|x| x == k)
        .expect("a key of the model") as u8
}

fn val(_: &Val) -> u8 {
    1
}

fn model_val(v: Option<u8>) -> SpockOption<Val> {
    match v {
        Some(_) => SpockOption::Some(Val::V1),
        None => SpockOption::None,
    }
}

impl Lsm {
    fn took(&mut self, r: Result<(), Refusal>) -> Applied {
        match r {
            Ok(()) => {
                self.read = None;
                Applied::Took
            }
            Err(why) => Applied::Refused(format!("{why:?}")),
        }
    }

    fn version(&self, e: &E) -> Version {
        Version {
            val: model_val(e.val),
            pinned: self.store.pinned(e),
        }
    }

    fn run(&self, r: &R) -> Map<Key, Vec<Version>> {
        KEYS.iter()
            .map(|k| {
                let vs = r
                    .get(&key(k))
                    .map_or(vec![], |vs| vs.iter().map(|e| self.version(e)).collect());
                (k.clone(), vs)
            })
            .collect()
    }
}

impl generated::Driver for Lsm {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Lsm {
            store: Store::new(MEM_CAP, L0_CAP),
            read: None,
        })
    }

    fn put(&mut self, k: Key, v: Val) -> Result<Applied, DriverError> {
        self.store.put(key(&k), val(&v));
        Ok(self.took(Ok(())))
    }

    fn del(&mut self, k: Key) -> Result<Applied, DriverError> {
        self.store.delete(key(&k));
        Ok(self.took(Ok(())))
    }

    fn flush(&mut self) -> Result<Applied, DriverError> {
        let r = self.store.flush();
        Ok(self.took(r))
    }

    fn snap(&mut self) -> Result<Applied, DriverError> {
        let r = self.store.snapshot();
        Ok(self.took(r))
    }

    fn release(&mut self) -> Result<Applied, DriverError> {
        let r = self.store.release();
        Ok(self.took(r))
    }

    fn get(&mut self, k: Key) -> Result<Applied, DriverError> {
        self.read = Some(self.store.get(key(&k)));
        Ok(Applied::Took)
    }

    fn get_snap(&mut self, k: Key) -> Result<Applied, DriverError> {
        match self.store.get_at_snapshot(key(&k)) {
            Ok(v) => {
                self.read = Some(v);
                Ok(Applied::Took)
            }
            Err(why) => Ok(Applied::Refused(format!("{why:?}"))),
        }
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let mem = self
            .store
            .mem()
            .iter()
            .map(|e| Entry {
                key: KEYS[e.key as usize].clone(),
                version: self.version(e),
            })
            .collect();
        Ok(Observation {
            mem: Some(mem),
            l0: Some(self.store.l0().iter().map(|r| self.run(r)).collect()),
            bottom: Some(self.run(self.store.bottom())),
            snap: Some(self.store.has_snapshot()),
            read: Some(match self.read {
                None => SpockOption::None,
                Some(v) => SpockOption::Some(model_val(v)),
            }),
        })
    }
}
