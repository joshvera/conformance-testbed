//! A lossy network for `paxos`'s 1a and 2a messages, as `specs/lossy/paxos_lossy.spock` models
//! it: beside the messages ever sent, the copies still in flight. A message is delivered only
//! while a copy is in flight, and delivery doesn't consume it. The network may lose a copy, and
//! may resend a 1a message whose copy it lost. Each method returns `Err` when it refuses.

use std::collections::BTreeSet;

use crate::paxos::{Accept, Ballot};

#[derive(Clone, Debug)]
pub struct Network<V> {
    sent_1a: BTreeSet<Ballot>,
    inflight_1a: BTreeSet<Ballot>,
    /// The 1a messages the network has resent, kept for its own diagnostics.
    resent: BTreeSet<Ballot>,
    sent_2a: BTreeSet<Accept<V>>,
    inflight_2a: BTreeSet<Accept<V>>,
}

impl<V: Ord + Clone + std::fmt::Debug> Default for Network<V> {
    fn default() -> Self {
        Network {
            sent_1a: BTreeSet::new(),
            inflight_1a: BTreeSet::new(),
            resent: BTreeSet::new(),
            sent_2a: BTreeSet::new(),
            inflight_2a: BTreeSet::new(),
        }
    }
}

impl<V: Ord + Clone + std::fmt::Debug> Network<V> {
    pub fn sent_1a(&self) -> &BTreeSet<Ballot> {
        &self.sent_1a
    }

    pub fn inflight_1a(&self) -> &BTreeSet<Ballot> {
        &self.inflight_1a
    }

    pub fn sent_2a(&self) -> &BTreeSet<Accept<V>> {
        &self.sent_2a
    }

    pub fn inflight_2a(&self) -> &BTreeSet<Accept<V>> {
        &self.inflight_2a
    }

    /// Sends a prepare for ballot `b`; sending one again puts a copy back in flight.
    pub fn send_1a(&mut self, b: Ballot) -> Result<(), String> {
        self.sent_1a.insert(b);
        self.inflight_1a.insert(b);
        Ok(())
    }

    /// Delivers a copy of the prepare for `b`, which stays in flight.
    pub fn deliver_1a(&self, b: Ballot) -> Result<(), String> {
        if !self.inflight_1a.contains(&b) {
            return Err(format!("no 1a message for ballot {b} in flight"));
        }
        Ok(())
    }

    pub fn lose_1a(&mut self, b: Ballot) -> Result<(), String> {
        if !self.inflight_1a.remove(&b) {
            return Err(format!("no 1a message for ballot {b} in flight to lose"));
        }
        Ok(())
    }

    /// Resends a prepare that was sent and whose copy was lost.
    pub fn resend_1a(&mut self, b: Ballot) -> Result<(), String> {
        if !self.sent_1a.contains(&b) || self.inflight_1a.contains(&b) {
            return Err(format!("1a {b} wasn't sent, or is still in flight"));
        }
        self.inflight_1a.insert(b);
        self.resent.insert(b);
        Ok(())
    }

    pub fn send_2a(&mut self, m: Accept<V>) -> Result<(), String> {
        self.sent_2a.insert(m.clone());
        self.inflight_2a.insert(m);
        Ok(())
    }

    /// Delivers a copy of the accept `m`, which stays in flight.
    pub fn deliver_2a(&self, m: &Accept<V>) -> Result<(), String> {
        if !self.inflight_2a.contains(m) {
            return Err(format!("no 2a message {m:?} in flight"));
        }
        Ok(())
    }

    pub fn lose_2a(&mut self, m: &Accept<V>) -> Result<(), String> {
        if !self.inflight_2a.remove(m) {
            return Err(format!("no 2a message {m:?} in flight to lose"));
        }
        Ok(())
    }
}
