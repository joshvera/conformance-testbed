//! A driver for `consensus::kvs` against `specs/kvs/kvs.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/kvs/kvs.spock --model small --lang rust` (a test
//! checks it is current).

#[rustfmt::skip]
pub mod generated;

use consensus::kvs::Store;
use generated::{Key, Map, Observation, SpockOption, State, TxId, Val};

const KEYS: [Key; 2] = [Key::K1, Key::K2];
const TXS: [TxId; 3] = [TxId::T1, TxId::T2, TxId::T3];

#[derive(Clone, Default)]
pub struct Kvs(Store<Key, Val, TxId>);

fn opt(v: Option<&Val>) -> SpockOption<Val> {
    v.cloned().into()
}

impl generated::Driver for Kvs {
    type Error = String;

    fn init(_: &State) -> Result<Self, String> {
        Ok(Kvs::default())
    }

    fn open_tx(&mut self, t: TxId) -> Result<(), String> {
        self.0.begin(t).map_err(|e| format!("{e:?}"))
    }

    fn add(&mut self, t: TxId, k: Key, v: Val) -> Result<(), String> {
        self.0.insert(&t, k, v).map_err(|e| format!("{e:?}"))
    }

    fn update(&mut self, t: TxId, k: Key, v: Val) -> Result<(), String> {
        self.0.update(&t, k, v).map_err(|e| format!("{e:?}"))
    }

    fn remove(&mut self, t: TxId, k: Key) -> Result<(), String> {
        self.0.delete(&t, k).map_err(|e| format!("{e:?}"))
    }

    fn rollback_tx(&mut self, t: TxId) -> Result<(), String> {
        self.0.rollback(&t).map_err(|e| format!("{e:?}"))
    }

    fn close_tx(&mut self, t: TxId) -> Result<(), String> {
        self.0.commit(&t).map_err(|e| format!("{e:?}"))
    }

    fn observe(&self) -> Observation {
        let s = &self.0;
        let view = |t: &TxId| -> Map<Key, SpockOption<Val>> {
            KEYS.iter()
                .map(|k| (k.clone(), opt(s.read(t, k).flatten())))
                .collect()
        };
        Observation {
            store: Some(KEYS.iter().map(|k| (k.clone(), opt(s.get(k)))).collect()),
            tx: Some(TXS.iter().filter(|t| s.is_open(t)).cloned().collect()),
            snapshot_store: Some(TXS.iter().map(|t| (t.clone(), view(t))).collect()),
            written: Some(TXS.iter().map(|t| (t.clone(), s.written(t))).collect()),
            missed: Some(TXS.iter().map(|t| (t.clone(), s.missed(t))).collect()),
        }
    }
}
