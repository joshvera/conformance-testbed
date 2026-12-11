//! A driver for `consensus::paxos` against `specs/paxos/paxos.spock`'s `three_acceptors`.
//!
//! `generated.rs` is `spock types specs/paxos/paxos.spock --model three_acceptors --lang rust`
//! (a test checks it is current). The driver plays the network: it holds the messages ever
//! sent and delivers the one each step names. It observes acceptor state by asking the
//! acceptors, never from the model.

#[rustfmt::skip]
pub mod generated;


use consensus::paxos::{self, Accept};
use generated::{
    Acceptor, Applied, DriverError, Map, Observation, Phase1b, Phase2a, Phase2b, State, Value,
};

/// The environment the driver plays, as the model's message sets describe it: every message
/// ever sent stays deliverable. Delivering a message never sent is refused here, by the
/// environment, before the implementation sees it; the model refuses it too (its `require m
/// in ...`). Every other refusal comes from the implementation.
pub mod network {
    use std::collections::BTreeSet;

    use consensus::paxos::{Accept, Promise};

    use super::generated::{Acceptor, Phase2b, Value};

    #[derive(Clone, Debug, Default)]
    pub struct Network {
        pub phase1a: BTreeSet<i64>,
        pub phase1b: BTreeSet<Promise<Acceptor, Value>>,
        pub phase2a: BTreeSet<Accept<Value>>,
        pub phase2b: BTreeSet<Phase2b>,
    }

    impl Network {
        /// Why the 1a message of ballot `b` can't be delivered, if it can't.
        pub fn undeliverable_1a(&self, b: i64) -> Option<String> {
            (!self.phase1a.contains(&b)).then(|| format!("no 1a message for ballot {b} to deliver"))
        }

        /// Why `m` can't be delivered, if it can't.
        pub fn undeliverable_2a(&self, m: &Accept<Value>) -> Option<String> {
            (!self.phase2a.contains(m)).then(|| format!("no 2a message {m:?} to deliver"))
        }
    }
}

#[derive(Clone)]
pub struct Paxos {
    acceptors: Vec<paxos::Acceptor<Acceptor, Value>>,
    proposer: paxos::Proposer<Acceptor>,
    network: network::Network,
}

impl Paxos {
    /// Everything the acceptors, the proposer and the network hold, for the infection audit
    /// (`harness::audit`): not mapped to the model.
    pub fn internals(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        for (i, a) in self.acceptors.iter().enumerate() {
            m.insert(format!("acceptor/{i}"), format!("{a:?}").into());
        }
        m.insert("proposer".into(), format!("{:?}", self.proposer).into());
        m.insert("network".into(), format!("{:?}", self.network).into());
        serde_json::Value::Object(m)
    }

    /// An acceptor the model names; any other is the driver's error.
    fn acceptor(
        &mut self,
        a: &Acceptor,
    ) -> Result<&mut paxos::Acceptor<Acceptor, Value>, DriverError> {
        self.acceptors
            .iter_mut()
            .find(|x| &x.id == a)
            .ok_or_else(|| DriverError::Broken(format!("no acceptor {a:?}")))
    }
}

impl generated::Driver for Paxos {
    fn init(state: &State) -> Result<Self, DriverError> {
        let ids: Vec<Acceptor> = state.max_bal.0.keys().cloned().collect();
        Ok(Paxos {
            acceptors: ids.iter().cloned().map(paxos::Acceptor::new).collect(),
            proposer: paxos::Proposer::new(paxos::majorities(&ids)),
            network: network::Network::default(),
        })
    }

    fn phase1a(&mut self, b: i64) -> Result<Applied, DriverError> {
        self.network.phase1a.insert(b);
        Ok(Applied::Took)
    }

    fn phase1b(&mut self, a: Acceptor, b: i64) -> Result<Applied, DriverError> {
        if let Some(why) = self.network.undeliverable_1a(b) {
            return Ok(Applied::Refused(why));
        }
        let Some(promise) = self.acceptor(&a)?.on_prepare(b) else {
            return Ok(Applied::Refused(format!("{a:?} refused prepare {b}")));
        };
        self.network.phase1b.insert(promise);
        Ok(Applied::Took)
    }

    fn phase2a(&mut self, b: i64, v: Value) -> Result<Applied, DriverError> {
        let Some(accept) = self.proposer.propose(b, &v, &self.network.phase1b) else {
            return Ok(Applied::Refused(format!(
                "leader of ballot {b} refused to propose {v:?}"
            )));
        };
        self.network.phase2a.insert(accept);
        Ok(Applied::Took)
    }

    fn phase2b(&mut self, a: Acceptor, m: Phase2a) -> Result<Applied, DriverError> {
        let accept = Accept {
            bal: m.bal,
            val: m.val,
        };
        if let Some(why) = self.network.undeliverable_2a(&accept) {
            return Ok(Applied::Refused(why));
        }
        let Some(vote) = self.acceptor(&a)?.on_accept(&accept) else {
            return Ok(Applied::Refused(format!("{a:?} refused {accept:?}")));
        };
        self.network.phase2b.insert(Phase2b {
            acc: vote.acc,
            bal: vote.bal,
            val: vote.val,
        });
        Ok(Applied::Took)
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let each = |f: &dyn Fn(&paxos::Acceptor<Acceptor, Value>) -> i64| -> Map<Acceptor, i64> {
            self.acceptors
                .iter()
                .map(|x| (x.id.clone(), f(x)))
                .collect()
        };
        let net = &self.network;
        Ok(Observation {
            max_bal: Some(each(&|x| x.max_bal())),
            max_vbal: Some(each(&|x| x.max_vbal())),
            max_val: Some(
                self.acceptors
                    .iter()
                    .map(|x| (x.id.clone(), x.max_val().cloned().into()))
                    .collect(),
            ),
            phase1a: Some(net.phase1a.clone()),
            phase1b: Some(
                net.phase1b
                    .iter()
                    .map(|m| Phase1b {
                        acc: m.acc.clone(),
                        bal: m.bal,
                        mbal: m.mbal,
                        mval: m.mval.clone().into(),
                    })
                    .collect(),
            ),
            phase2a: Some(
                net.phase2a
                    .iter()
                    .map(|m| Phase2a {
                        bal: m.bal,
                        val: m.val.clone(),
                    })
                    .collect(),
            ),
            phase2b: Some(net.phase2b.clone()),
        })
    }
}
