//! A driver for `consensus::quepaxa` against `specs/quepaxa/quepaxa.spock`: [`Small`] for
//! model `small`, [`RoundTwo`] and [`RoundTwoH3`] for `round_two` and `round_two_h3`, which
//! start in round 2.
//!
//! `generated.rs` is `spock types specs/quepaxa/quepaxa.spock --model round_two_h3 --lang
//! rust` (a test checks it is current); the models share their types. The driver plays the network: it holds the records sent and
//! the summaries returned, and delivers what each step names. It observes recorders and
//! proposers by asking them, never from the model.

#[rustfmt::skip]
pub mod generated;

use std::collections::{BTreeMap, BTreeSet};

use consensus::quepaxa::{self as qp, Proposal};
use generated::{Isr, Map, Observation, Prop, Recorder, Reply, Request, State};

/// QuePaxa for a model whose leader priority is `H` and whose last step is `LAST`: the
/// driver refuses to go past `LAST`, as the model's bound is not the protocol's.
pub type Small = QuePaxa<2, 6>;
pub type RoundTwo = QuePaxa<2, 11>;
pub type RoundTwoH3 = QuePaxa<3, 11>;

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
pub struct QuePaxa<const H: i64, const LAST: i64> {
    recorders: BTreeMap<Recorder, qp::Recorder>,
    proposers: BTreeMap<i64, qp::Proposer>,
    requests: BTreeSet<Request>,
    replies: BTreeSet<Reply>,
}

impl<const H: i64, const LAST: i64> QuePaxa<H, LAST> {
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

impl<const H: i64, const LAST: i64> generated::Driver for QuePaxa<H, LAST> {
    type Error = String;

    /// Starts recorders and proposers in `state`, with the records and summaries in flight
    /// it names: the model's initial state, or round 2's start.
    fn init(state: &State) -> Result<Self, String> {
        let recorders: BTreeMap<Recorder, qp::Recorder> = state
            .isr
            .0
            .iter()
            .map(|(r, x)| {
                let recorder = qp::Recorder {
                    step: x.s,
                    first: dec(x.fc),
                    current: dec(x.ac),
                    prior: dec(x.ap),
                };
                (r.clone(), recorder)
            })
            .collect();
        let mut proposers = BTreeMap::new();
        for (&i, x) in &state.prop.0 {
            let proposal = dec(x.p).ok_or_else(|| format!("proposer {i} has no proposal"))?;
            let mut p = qp::Proposer::at(i, H, recorders.len(), x.s, proposal);
            p.decided = match x.decided {
                generated::SpockOption::Some(v) => Some(v),
                generated::SpockOption::None => None,
            };
            proposers.insert(i, p);
        }
        Ok(QuePaxa {
            recorders,
            proposers,
            requests: state.requests.clone(),
            replies: state.replies.clone(),
        })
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
        // A summary to a step its proposer has left, or after it decided, is never read: the
        // network drops it.
        let p = &self.proposers[&m.from];
        if m.s != p.step || p.decided.is_some() {
            return Ok(());
        }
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

    fn gather(&mut self, i: i64, q: BTreeSet<Recorder>, d: i64) -> Result<(), String> {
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
        if !(1..H).contains(&d) {
            return Err(format!("no priority {d} to draw below {H}"));
        }
        let record = p
            .gather(&summaries, d)
            .ok_or_else(|| format!("proposer {i} can't act on {q:?}"))?;
        // A draw is an input only where the next record is a leaderless phase 0's.
        if d != 1 && !(record.is_some() && p.leaderless()) {
            return Err(format!("proposer {i} draws no priority here"));
        }
        if p.step > LAST {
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
