//! Two-phase commit, sans-IO: a coordinator (transaction manager) and participants (resource
//! managers). Each returns the message it sends; the caller delivers messages.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Vote {
    Prepared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Decision {
    Commit,
    Abort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Working,
    Prepared,
    Committed,
    Aborted,
}

/// A participant.
#[derive(Clone, Debug)]
pub struct Participant {
    phase: Phase,
}

impl Default for Participant {
    fn default() -> Self {
        Participant {
            phase: Phase::Working,
        }
    }
}

impl Participant {
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Votes to commit: the vote to send, or `None` once it has left the working phase.
    pub fn prepare(&mut self) -> Option<Vote> {
        if self.phase != Phase::Working {
            return None;
        }
        self.phase = Phase::Prepared;
        Some(Vote::Prepared)
    }

    /// Aborts on its own; only while still working (a prepared participant must wait).
    pub fn abort_unilaterally(&mut self) -> bool {
        if self.phase != Phase::Working {
            return false;
        }
        self.phase = Phase::Aborted;
        true
    }

    /// Applies the coordinator's decision.
    pub fn on_decision(&mut self, d: Decision) {
        self.phase = match d {
            Decision::Commit => Phase::Committed,
            Decision::Abort => Phase::Aborted,
        };
    }
}

/// The coordinator for a fixed set of participants `P`.
#[derive(Clone, Debug)]
pub struct Coordinator<P: Ord + Clone> {
    participants: BTreeSet<P>,
    prepared: BTreeSet<P>,
    decision: Option<Decision>,
}

impl<P: Ord + Clone> Coordinator<P> {
    pub fn new(participants: impl IntoIterator<Item = P>) -> Self {
        Coordinator {
            participants: participants.into_iter().collect(),
            prepared: BTreeSet::new(),
            decision: None,
        }
    }

    pub fn prepared(&self) -> &BTreeSet<P> {
        &self.prepared
    }

    pub fn decision(&self) -> Option<Decision> {
        self.decision
    }

    /// Records `p`'s vote; ignored once decided.
    pub fn on_vote(&mut self, p: P, _vote: Vote) -> bool {
        if self.decision.is_some() {
            return false;
        }
        self.prepared.insert(p);
        true
    }

    /// Decides to commit once every participant has voted: the decision to broadcast.
    pub fn commit(&mut self) -> Option<Decision> {
        if self.decision.is_some() || self.prepared.len() < self.participants.len() {
            return None;
        }
        self.decision = Some(Decision::Commit);
        self.decision
    }

    /// Decides to abort, any time before deciding.
    pub fn abort(&mut self) -> Option<Decision> {
        if self.decision.is_some() {
            return None;
        }
        self.decision = Some(Decision::Abort);
        self.decision
    }
}
