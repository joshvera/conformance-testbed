//! A driver for `consensus::paxos` against `specs/paxos/paxos.spock`'s models of 1 to 4
//! acceptors (`three_acceptors` is the cover model).
//!
//! `generated.rs` is `spock types specs/paxos/paxos.spock --model four_acceptors --lang rust`
//! (a test checks it is current), so its types name every acceptor any model has; [`in_model`]
//! keeps a model's probes to its own acceptors and values. The driver plays the network: it holds the messages ever
//! sent and delivers the one each step names. It observes acceptor state by asking the
//! acceptors, never from the model.

#[rustfmt::skip]
pub mod generated;


use consensus::paxos::{self, Accept};
use serde_json::Value as Json;
use generated::{
    Acceptor, Applied, DriverError, Map, Observation, Phase1b, Phase2a, Phase2b, State, Value,
};

/// Whether every acceptor and value an input's arguments name is one of `model`'s.
/// `generated::Action::all()` lists inputs over `four_acceptors`' types; a model of fewer
/// acceptors (or, for `one_acceptor_walk`, one value) must not be probed with the others.
pub fn in_model(model: &str, args: &Json) -> bool {
    fn names(v: &Json, out: &mut Vec<String>) {
        match v {
            Json::String(s) => out.push(s.clone()),
            Json::Array(xs) => xs.iter().for_each(|x| names(x, out)),
            Json::Object(m) => m.values().for_each(|x| names(x, out)),
            _ => {}
        }
    }
    let (acceptors, values): (usize, usize) = match model {
        "one_acceptor_walk" | "one_acceptor" => (1, 1),
        "two_acceptors" | "two_acceptors_walk" => (2, 2),
        "four_acceptors" | "four_acceptors_walk" => (4, 2),
        _ => (3, 2),
    };
    let mut seen = vec![];
    names(args, &mut seen);
    seen.iter().all(|n| {
        let index = |prefix: char| {
            n.strip_prefix(prefix)
                .and_then(|i| i.parse::<usize>().ok())
        };
        match (index('a'), index('v')) {
            (Some(i), _) => i <= acceptors,
            (_, Some(i)) => i <= values,
            _ => true,
        }
    })
}

/// The environment the driver plays, as the model's message sets describe it: every message
/// ever sent stays deliverable. Delivering a message never sent is refused here, by the
/// environment, before the implementation sees it; the model refuses it too (its `require m
/// in ...`). Every other refusal comes from the implementation.
pub mod network {
    use std::collections::BTreeSet;

    use consensus::paxos::{Accept, Promise};

    use super::generated::{Acceptor, Phase2b, Value};

    #[derive(Clone, Default)]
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
