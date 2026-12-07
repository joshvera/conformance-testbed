//! A driver for `consensus::kvs` against `specs/kvs/kvs.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/kvs/kvs.spock --model small --lang rust` (a test
//! checks it is current).

#[rustfmt::skip]
pub mod generated;

use consensus::kvs::Store;
use generated::{Applied, DriverError, Key, Map, Observation, SpockOption, State, TxId, Val};

const KEYS: [Key; 2] = [Key::K1, Key::K2];
const TXS: [TxId; 3] = [TxId::T1, TxId::T2, TxId::T3];

#[derive(Clone, Default)]
pub struct Kvs(Store<Key, Val, TxId>);

impl Kvs {
    /// Everything the store holds, for the infection audit (`harness::audit`): not mapped to
    /// the model.
    pub fn internals(&self) -> serde_json::Value {
        serde_json::json!({ "store": format!("{:?}", self.0) })
    }
}

fn opt(v: Option<&Val>) -> SpockOption<Val> {
    v.cloned().into()
}

/// The store refuses what snapshot isolation forbids; each refusal is the model's guard.
fn applied<E: std::fmt::Debug>(r: Result<(), E>) -> Applied {
    match r {
        Ok(()) => Applied::Took,
        Err(e) => Applied::Refused(format!("{e:?}")),
    }
}

impl generated::Driver for Kvs {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(Kvs::default())
    }

    fn open_tx(&mut self, t: TxId) -> Result<Applied, DriverError> {
        Ok(applied(self.0.begin(t)))
    }

    fn add(&mut self, t: TxId, k: Key, v: Val) -> Result<Applied, DriverError> {
        Ok(applied(self.0.insert(&t, k, v)))
    }

    fn update(&mut self, t: TxId, k: Key, v: Val) -> Result<Applied, DriverError> {
        Ok(applied(self.0.update(&t, k, v)))
    }

    fn remove(&mut self, t: TxId, k: Key) -> Result<Applied, DriverError> {
        Ok(applied(self.0.delete(&t, k)))
    }

    fn rollback_tx(&mut self, t: TxId) -> Result<Applied, DriverError> {
        Ok(applied(self.0.rollback(&t)))
    }

    fn close_tx(&mut self, t: TxId) -> Result<Applied, DriverError> {
        Ok(applied(self.0.commit(&t)))
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let s = &self.0;
        let view = |t: &TxId| -> Map<Key, SpockOption<Val>> {
            KEYS.iter()
                .map(|k| (k.clone(), opt(s.read(t, k).flatten())))
                .collect()
        };
        Ok(Observation {
            store: Some(KEYS.iter().map(|k| (k.clone(), opt(s.get(k)))).collect()),
            tx: Some(TXS.iter().filter(|t| s.is_open(t)).cloned().collect()),
            snapshot_store: Some(TXS.iter().map(|t| (t.clone(), view(t))).collect()),
            written: Some(TXS.iter().map(|t| (t.clone(), s.written(t))).collect()),
            missed: Some(TXS.iter().map(|t| (t.clone(), s.missed(t))).collect()),
        })
    }
}
