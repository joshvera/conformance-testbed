//! A driver for `consensus::quepaxa` against `specs/quepaxa/quepaxa.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/quepaxa/quepaxa.spock --model small --lang rust` (a
//! test checks it is current). The driver plays the network: it holds the records sent and
//! the summaries returned, and delivers what each step names. It observes recorders and
//! proposers by asking them, never from the model.

#[rustfmt::skip]
pub mod generated;

use std::collections::{BTreeMap, BTreeSet};

use consensus::quepaxa::{self as qp, Proposal};
use generated::{Isr, Map, Observation, Prop, Recorder, Reply, Request, State};

/// `small`'s `LAST_STEP`, after round 1's phase 2: the driver refuses
/// to go past it, as the model's bound is not the protocol's.
const LAST_STEP: i64 = 6;

/// A proposal as the model writes one: `priority * 10 + proposer`, 0 for none.
fn enc(p: Option<Proposal>) -> i64 {
    p.map_or(0, |p| p.priority * 10 + p.proposer)
}

fn dec(v: i64) -> Option<Proposal> {
    (v != 0).then_some(Proposal {
        priority: v / 10,
        proposer: v % 10,
    })
}

#[derive(Clone)]
pub struct QuePaxa {
    recorders: BTreeMap<Recorder, qp::Recorder>,
    proposers: BTreeMap<i64, qp::Proposer>,
    requests: BTreeSet<Request>,
    replies: BTreeSet<Reply>,
}

impl QuePaxa {
    fn proposer(&mut self, i: i64) -> Result<&mut qp::Proposer, String> {
        self.proposers
            .get_mut(&i)
            .ok_or_else(|| format!("no proposer {i}"))
    }

    /// Sends proposer `i`'s record of step `s` to every recorder.
    fn send(&mut self, i: i64, (s, v): (i64, Proposal)) {
        for r in self.recorders.keys() {
            self.requests.insert(Request {
                from: i,
                to: r.clone(),
                s,
                v: enc(Some(v)),
            });
        }
    }
}

impl generated::Driver for QuePaxa {
    type Error = String;

    fn init(state: &State) -> Result<Self, String> {
        let recorders: BTreeMap<Recorder, qp::Recorder> = state
            .isr
            .0
            .keys()
            .map(|r| (r.clone(), qp::Recorder::default()))
            .collect();
        // The leader's initial proposal carries the top priority.
        let top = state.prop.0.get(&1).ok_or("no proposer 1")?.p / 10;
        let proposers: BTreeMap<i64, qp::Proposer> = state
            .prop
            .0
            .keys()
            .map(|&i| (i, qp::Proposer::new(i, top, recorders.len())))
            .collect();
        let mut system = QuePaxa {
            recorders,
            proposers: proposers.clone(),
            requests: BTreeSet::new(),
            replies: BTreeSet::new(),
        };
        // Each proposer starts having sent its first step's record.
        for (i, p) in proposers {
            system.send(i, p.record());
        }
        Ok(system)
    }

    fn record(&mut self, r: Recorder, m: Request) -> Result<(), String> {
        if m.to != r || !self.requests.contains(&m) {
            return Err(format!("no record {m:?} for {r:?} to deliver"));
        }
        let v = dec(m.v).ok_or("a record of no proposal")?;
        let summary = self
            .recorders
            .get_mut(&r)
            .ok_or_else(|| format!("no recorder {r:?}"))?
            .record(m.s, v);
        self.requests.remove(&m);
        self.replies.insert(Reply {
            from: r,
            to: m.from,
            s: m.s,
            rs: summary.step,
            f: enc(summary.first),
            a: enc(summary.prior),
        });
        Ok(())
    }

    fn gather(&mut self, i: i64, q: BTreeSet<Recorder>) -> Result<(), String> {
        let mut p = self.proposer(i)?.clone();
        let step = p.step;
        let mut summaries = vec![];
        for r in &q {
            let m = self
                .replies
                .iter()
                .find(|m| &m.from == r && m.to == i && m.s == step)
                .ok_or_else(|| format!("no reply from {r:?} to proposer {i} at step {step}"))?;
            summaries.push(qp::Summary {
                step: m.rs,
                first: dec(m.f),
                prior: dec(m.a),
            });
        }
        let record = p
            .gather(&summaries)
            .ok_or_else(|| format!("proposer {i} can't act on {q:?}"))?;
        if p.step > LAST_STEP {
            return Err(format!("proposer {i} would pass the model's last step"));
        }
        self.proposers.insert(i, p);
        self.replies.retain(|m| !(m.to == i && m.s == step));
        if let Some(record) = record {
            self.send(i, record);
        }
        Ok(())
    }

    fn observe(&self) -> Observation {
        let isr: Map<Recorder, Isr> = self
            .recorders
            .iter()
            .map(|(r, x)| {
                let isr = Isr {
                    s: x.step,
                    fc: enc(x.first),
                    ac: enc(x.current),
                    ap: enc(x.prior),
                };
                (r.clone(), isr)
            })
            .collect();
        let prop: Map<i64, Prop> = self
            .proposers
            .iter()
            .map(|(&i, p)| {
                let prop = Prop {
                    s: p.step,
                    p: enc(Some(p.proposal)),
                    decided: p.decided.into(),
                };
                (i, prop)
            })
            .collect();
        Observation {
            isr: Some(isr),
            prop: Some(prop),
            requests: Some(self.requests.clone()),
            replies: Some(self.replies.clone()),
        }
    }
}
