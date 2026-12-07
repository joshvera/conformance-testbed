//! The store's invariant assertions: the stress baseline's oracle (F0006, stage 1).
//!
//! Written with the correct store, before any class bug existed, and kept out of
//! `store.rs` so the bugs' author never saw them. Each check reads a consistent snapshot: it
//! holds every stripe lock (in stripe order) and the ledger lock, so no operation is
//! mid-critical-section.

use crate::store::{CAP, Store};

/// Checks the store's invariants; `quiet` adds those that hold only with nothing in flight.
pub fn check(store: &Store, quiet: bool) -> Result<(), String> {
    let stripes: Vec<_> = store.stripes.iter().map(|s| s.lock().unwrap()).collect();
    let ledger = store.ledger.lock().unwrap();
    let mut sum = 0;
    for (s, st) in stripes.iter().enumerate() {
        for (i, b) in st.bal.iter().enumerate() {
            if !(0..=CAP).contains(b) {
                return Err(format!(
                    "stripe {s} slot {i}: balance {b} outside 0..={CAP}"
                ));
            }
            let h = st.held[i];
            if h < 0 {
                return Err(format!("stripe {s} slot {i}: held {h} < 0"));
            }
            if quiet && h != 0 {
                return Err(format!(
                    "stripe {s} slot {i}: held {h} with nothing in flight"
                ));
            }
        }
        let total: i64 = st.bal.iter().sum();
        if st.total != total {
            return Err(format!(
                "stripe {s}: total {} but balances sum to {total}",
                st.total
            ));
        }
        sum += total;
    }
    if sum != ledger.deposited {
        return Err(format!(
            "balances sum to {sum} but {} was deposited",
            ledger.deposited
        ));
    }
    Ok(())
}
