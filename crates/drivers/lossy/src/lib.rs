//! A driver for `consensus::paxos` over `consensus::lossy`'s network, against
//! `specs/lossy/paxos_lossy.spock`. It is the Paxos driver with the network in place of its
//! sets of 1a and 2a messages.
//!
//! `generated.rs` is `spock types specs/lossy/paxos_lossy.spock --model lossy_visible --lang
//! rust` (a test checks it is current). It is generated from `lossy_visible` because `spock
//! types` leaves a model's hidden actions out of `Action` and `Driver`, and a test drives
//! the network's steps too: the ones a witness takes, and faults a policy injects. Which of
//! them a log shows is the harness's business, not the driver's.

#[rustfmt::skip]
pub mod generated;

use std::collections::BTreeSet;

use consensus::lossy::Network;
use consensus::paxos::{self, Accept, Promise};
use generated::{
    Acceptor, Applied, DriverError, Map, Observation, Phase1b, Phase2a, Phase2b, State, Value,
};

/// The network's answer as a step's: what it refuses (a message not in flight), the model's
/// network refuses too.
fn network(r: Result<(), String>) -> Applied {
    match r {
        Ok(()) => Applied::Took,
        Err(why) => Applied::Refused(why),
    }
}

#[derive(Clone)]
pub struct Lossy {
    acceptors: Vec<paxos::Acceptor<Acceptor, Value>>,
    proposer: paxos::Proposer<Acceptor>,
    network: Network<Value>,
    phase1b: BTreeSet<Promise<Acceptor, Value>>,
    phase2b: BTreeSet<Phase2b>,
}

impl Lossy {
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

fn accept(m: Phase2a) -> Accept<Value> {
    Accept {
        bal: m.bal,
        val: m.val,
    }
}

fn phase2a(m: &Accept<Value>) -> Phase2a {
    Phase2a {
        bal: m.bal,
        val: m.val.clone(),
    }
}

impl generated::Driver for Lossy {
    fn init(state: &State) -> Result<Self, DriverError> {
        let ids: Vec<Acceptor> = state.max_bal.0.keys().cloned().collect();
        Ok(Lossy {
            acceptors: ids.iter().cloned().map(paxos::Acceptor::new).collect(),
            proposer: paxos::Proposer::new(paxos::majorities(&ids)),
            network: Network::default(),
            phase1b: BTreeSet::new(),
            phase2b: BTreeSet::new(),
        })
    }

    fn phase1a(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(network(self.network.send_1a(b)))
    }

    fn phase1b(&mut self, a: Acceptor, b: i64) -> Result<Applied, DriverError> {
        if let Err(why) = self.network.deliver_1a(b) {
            return Ok(Applied::Refused(why));
        }
        let Some(promise) = self.acceptor(&a)?.on_prepare(b) else {
            return Ok(Applied::Refused(format!("{a:?} refused prepare {b}")));
        };
        self.phase1b.insert(promise);
        Ok(Applied::Took)
    }

    fn phase2a(&mut self, b: i64, v: Value) -> Result<Applied, DriverError> {
        let Some(accept) = self.proposer.propose(b, &v, &self.phase1b) else {
            return Ok(Applied::Refused(format!(
                "leader of ballot {b} refused to propose {v:?}"
            )));
        };
        Ok(network(self.network.send_2a(accept)))
    }

    fn phase2b(&mut self, a: Acceptor, m: Phase2a) -> Result<Applied, DriverError> {
        let accept = accept(m);
        if let Err(why) = self.network.deliver_2a(&accept) {
            return Ok(Applied::Refused(why));
        }
        let Some(vote) = self.acceptor(&a)?.on_accept(&accept) else {
            return Ok(Applied::Refused(format!("{a:?} refused {accept:?}")));
        };
        self.phase2b.insert(Phase2b {
            acc: vote.acc,
            bal: vote.bal,
            val: vote.val,
        });
        Ok(Applied::Took)
    }

    fn lose_1a(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(network(self.network.lose_1a(b)))
    }

    fn resend_1a(&mut self, b: i64) -> Result<Applied, DriverError> {
        Ok(network(self.network.resend_1a(b)))
    }

    fn lose_2a(&mut self, m: Phase2a) -> Result<Applied, DriverError> {
        Ok(network(self.network.lose_2a(&accept(m))))
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let each = |f: &dyn Fn(&paxos::Acceptor<Acceptor, Value>) -> i64| -> Map<Acceptor, i64> {
            self.acceptors
                .iter()
                .map(|x| (x.id.clone(), f(x)))
                .collect()
        };
        Ok(Observation {
            max_bal: Some(each(&|x| x.max_bal())),
            max_vbal: Some(each(&|x| x.max_vbal())),
            max_val: Some(
                self.acceptors
                    .iter()
                    .map(|x| (x.id.clone(), x.max_val().cloned().into()))
                    .collect(),
            ),
            phase1a: Some(self.network.sent_1a().clone()),
            phase1b: Some(
                self.phase1b
                    .iter()
                    .map(|m| Phase1b {
                        acc: m.acc.clone(),
                        bal: m.bal,
                        mbal: m.mbal,
                        mval: m.mval.clone().into(),
                    })
                    .collect(),
            ),
            phase2a: Some(self.network.sent_2a().iter().map(phase2a).collect()),
            phase2b: Some(self.phase2b.clone()),
            inflight_1a: Some(self.network.inflight_1a().clone()),
            inflight_2a: Some(self.network.inflight_2a().iter().map(phase2a).collect()),
        })
    }
}
