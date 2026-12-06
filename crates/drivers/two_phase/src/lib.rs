//! A driver for `consensus::two_phase` against `specs/two_phase/two_phase.spock`'s
//! `three_rms`.
//!
//! `generated.rs` is `spock types specs/two_phase/two_phase.spock --model three_rms --lang
//! rust` (a test checks it is current). The driver is the network: it keeps every message
//! sent, and delivers one when the model's step names it.

#[rustfmt::skip]
pub mod generated;

use std::collections::{BTreeMap, BTreeSet};

use consensus::two_phase::{Coordinator, Decision, Participant, Phase, Vote};
use generated::{Applied, DriverError, Map, Message, Observation, RM, RMState, State, TMState};

const RMS: [RM; 3] = [RM::R1, RM::R2, RM::R3];

#[derive(Clone)]
pub struct TwoPhase {
    tm: Coordinator<RM>,
    rms: BTreeMap<RM, Participant>,
    msgs: BTreeSet<Message>,
}

impl TwoPhase {
    fn rm(&mut self, rm: &RM) -> &mut Participant {
        self.rms.get_mut(rm).expect("a known resource manager")
    }

    fn decide(&mut self, d: Option<Decision>) -> Applied {
        let Some(d) = d else {
            return Applied::Refused("the coordinator can't decide that now".into());
        };
        self.msgs.insert(match d {
            Decision::Commit => Message::Commit,
            Decision::Abort => Message::Abort,
        });
        Applied::Took
    }

    fn deliver(&mut self, rm: RM, m: Message, d: Decision) -> Applied {
        if !self.msgs.contains(&m) {
            return Applied::Refused(format!("{m:?} was never sent"));
        }
        self.rm(&rm).on_decision(d);
        Applied::Took
    }
}

impl generated::Driver for TwoPhase {
    fn init(_: &State) -> Result<Self, DriverError> {
        Ok(TwoPhase {
            tm: Coordinator::new(RMS),
            rms: RMS.iter().map(|r| (r.clone(), Participant::default())).collect(),
            msgs: BTreeSet::new(),
        })
    }

    fn tm_rcv_prepared(&mut self, rm: RM) -> Result<Applied, DriverError> {
        if !self.msgs.contains(&Message::PreparedMsg { rm: rm.clone() }) {
            return Ok(Applied::Refused(format!("{rm:?} never voted")));
        }
        Ok(if self.tm.on_vote(rm, Vote::Prepared) {
            Applied::Took
        } else {
            Applied::Refused("the coordinator has decided".into())
        })
    }

    fn tm_commit(&mut self) -> Result<Applied, DriverError> {
        let d = self.tm.commit();
        Ok(self.decide(d))
    }

    fn tm_abort(&mut self) -> Result<Applied, DriverError> {
        let d = self.tm.abort();
        Ok(self.decide(d))
    }

    fn rm_prepare(&mut self, rm: RM) -> Result<Applied, DriverError> {
        if self.rm(&rm).prepare().is_none() {
            return Ok(Applied::Refused("not working".into()));
        }
        self.msgs.insert(Message::PreparedMsg { rm });
        Ok(Applied::Took)
    }

    fn rm_choose_to_abort(&mut self, rm: RM) -> Result<Applied, DriverError> {
        Ok(if self.rm(&rm).abort_unilaterally() {
            Applied::Took
        } else {
            Applied::Refused("not working".into())
        })
    }

    fn rm_rcv_commit(&mut self, rm: RM) -> Result<Applied, DriverError> {
        Ok(self.deliver(rm, Message::Commit, Decision::Commit))
    }

    fn rm_rcv_abort(&mut self, rm: RM) -> Result<Applied, DriverError> {
        Ok(self.deliver(rm, Message::Abort, Decision::Abort))
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let phase = |p: Phase| match p {
            Phase::Working => RMState::Working,
            Phase::Prepared => RMState::Prepared,
            Phase::Committed => RMState::Committed,
            Phase::Aborted => RMState::Aborted,
        };
        Ok(Observation {
            rm_state: Some(Map(self
                .rms
                .iter()
                .map(|(r, p)| (r.clone(), phase(p.phase())))
                .collect())),
            tm_state: Some(match self.tm.decision() {
                None => TMState::Init,
                Some(d) => TMState::Done {
                    committed: d == Decision::Commit,
                },
            }),
            tm_prepared: Some(self.tm.prepared().clone()),
            msgs: Some(self.msgs.clone()),
        })
    }
}
