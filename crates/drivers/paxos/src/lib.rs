//! A driver for `consensus::paxos` against `specs/paxos/paxos.spock`'s `three_acceptors`.
//!
//! `generated.rs` is `spock types specs/paxos/paxos.spock --model three_acceptors --lang rust`
//! (a test checks it is current). The driver plays the network: it holds the messages ever
//! sent and delivers the one each step names. It observes acceptor state by asking the
//! acceptors, never from the model.

#[rustfmt::skip]
pub mod generated;

use std::collections::BTreeSet;

use consensus::paxos::{self, Accept, Promise};
use generated::{Acceptor, Map, Observation, Phase1b, Phase2a, Phase2b, State, Value};

#[derive(Clone)]
pub struct Paxos {
    acceptors: Vec<paxos::Acceptor<Acceptor, Value>>,
    proposer: paxos::Proposer<Acceptor>,
    phase1a: BTreeSet<i64>,
    phase1b: BTreeSet<Promise<Acceptor, Value>>,
    phase2a: BTreeSet<Accept<Value>>,
    phase2b: BTreeSet<Phase2b>,
}

impl Paxos {
    fn acceptor(&mut self, a: &Acceptor) -> Result<&mut paxos::Acceptor<Acceptor, Value>, String> {
        self.acceptors
            .iter_mut()
            .find(|x| &x.id == a)
            .ok_or_else(|| format!("no acceptor {a:?}"))
    }
}

impl generated::Driver for Paxos {
    type Error = String;

    fn init(state: &State) -> Result<Self, String> {
        let ids: Vec<Acceptor> = state.max_bal.0.keys().cloned().collect();
        Ok(Paxos {
            acceptors: ids.iter().cloned().map(paxos::Acceptor::new).collect(),
            proposer: paxos::Proposer::new(paxos::majorities(&ids)),
            phase1a: BTreeSet::new(),
            phase1b: BTreeSet::new(),
            phase2a: BTreeSet::new(),
            phase2b: BTreeSet::new(),
        })
    }

    fn phase1a(&mut self, b: i64) -> Result<(), String> {
        self.phase1a.insert(b);
        Ok(())
    }

    fn phase1b(&mut self, a: Acceptor, b: i64) -> Result<(), String> {
        if !self.phase1a.contains(&b) {
            return Err(format!("no 1a message for ballot {b} to deliver"));
        }
        let promise = self
            .acceptor(&a)?
            .on_prepare(b)
            .ok_or_else(|| format!("{a:?} refused prepare {b}"))?;
        self.phase1b.insert(promise);
        Ok(())
    }

    fn phase2a(&mut self, b: i64, v: Value) -> Result<(), String> {
        let accept = self
            .proposer
            .propose(b, &v, &self.phase1b)
            .ok_or_else(|| format!("leader of ballot {b} refused to propose {v:?}"))?;
        self.phase2a.insert(accept);
        Ok(())
    }

    fn phase2b(&mut self, a: Acceptor, m: Phase2a) -> Result<(), String> {
        let accept = Accept {
            bal: m.bal,
            val: m.val,
        };
        if !self.phase2a.contains(&accept) {
            return Err(format!("no 2a message {accept:?} to deliver"));
        }
        let vote = self
            .acceptor(&a)?
            .on_accept(&accept)
            .ok_or_else(|| format!("{a:?} refused {accept:?}"))?;
        self.phase2b.insert(Phase2b {
            acc: vote.acc,
            bal: vote.bal,
            val: vote.val,
        });
        Ok(())
    }

    fn observe(&self) -> Observation {
        let each = |f: &dyn Fn(&paxos::Acceptor<Acceptor, Value>) -> i64| -> Map<Acceptor, i64> {
            self.acceptors
                .iter()
                .map(|x| (x.id.clone(), f(x)))
                .collect()
        };
        Observation {
            max_bal: Some(each(&|x| x.max_bal())),
            max_vbal: Some(each(&|x| x.max_vbal())),
            max_val: Some(
                self.acceptors
                    .iter()
                    .map(|x| (x.id.clone(), x.max_val().cloned().into()))
                    .collect(),
            ),
            phase1a: Some(self.phase1a.clone()),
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
            phase2a: Some(
                self.phase2a
                    .iter()
                    .map(|m| Phase2a {
                        bal: m.bal,
                        val: m.val.clone(),
                    })
                    .collect(),
            ),
            phase2b: Some(self.phase2b.clone()),
        }
    }
}
