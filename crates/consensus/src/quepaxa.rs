//! QuePaxa's consensus on one slot (Tennage et al., SOSP 2023, §4.2), sans-IO. A recorder is
//! an interval summary register (Algorithm 3); a proposer runs Algorithm 4, one step per
//! quorum of replies. Messages are values in and out; `None` is a refusal, which changes
//! nothing.
//!
//! The model is `specs/quepaxa/quepaxa.spock`.

/// A prioritized proposal. Ordered by priority, then proposer, so `max` is Algorithm 4's
/// "best"; the proposer's id is also its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Proposal {
    pub priority: i64,
    pub proposer: i64,
}

/// What a recorder returns: its step, the first proposal of that step, and the aggregate of
/// the step before it (Algorithm 2's `(S, F[S], A[S-1])`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Summary {
    pub step: i64,
    pub first: Option<Proposal>,
    pub prior: Option<Proposal>,
}

/// An interval summary register in constant space (Algorithm 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorder {
    pub step: i64,
    pub first: Option<Proposal>,
    pub current: Option<Proposal>,
    pub prior: Option<Proposal>,
}

impl Recorder {
    /// `record(s, v)`: a value of the current step joins its aggregate; one of a higher step
    /// starts it; one of a lower step is discarded.
    pub fn record(&mut self, s: i64, v: Proposal) -> Summary {
        if s == self.step {
            self.current = self.current.max(Some(v));
        } else if s > self.step {
            self.prior = if s == self.step + 1 {
                self.current
            } else {
                None
            };
            self.step = s;
            self.first = Some(v);
            self.current = Some(v);
        }
        Summary {
            step: self.step,
            first: self.first,
            prior: self.prior,
        }
    }
}

/// A proposer for one slot (Algorithm 4). Step `4 * round + phase`, starting at round 1.
/// Each step sends one record to every recorder and acts on a quorum of their replies; the
/// next step's record goes out as the proposer moves to it, so a proposer starts having sent
/// step 4's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposer {
    pub id: i64,
    /// The priority reserved for the leader of round 1, `H`.
    top: i64,
    quorum: usize,
    pub step: i64,
    /// The working proposal.
    pub proposal: Proposal,
    pub decided: Option<i64>,
}

impl Proposer {
    /// Proposer `id` among `recorders` recorders; proposer 1 leads round 1 with priority `top`.
    pub fn new(id: i64, top: i64, recorders: usize) -> Self {
        let f = (recorders - 1) / 2;
        Proposer {
            id,
            top,
            quorum: recorders - f,
            step: 4,
            proposal: Proposal {
                priority: top,
                proposer: id,
            },
            decided: None,
        }
    }

    /// Proposer `id` part way through: at `step`, with working proposal `proposal`, as a
    /// test starting from a later round needs.
    pub fn at(id: i64, top: i64, recorders: usize, step: i64, proposal: Proposal) -> Self {
        Proposer {
            step,
            proposal,
            ..Proposer::new(id, top, recorders)
        }
    }

    /// Whether this step's record is a leaderless phase 0's: every round's phase 0 but the
    /// first, and the first's for all but its leader, proposer 1.
    pub fn leaderless(&self) -> bool {
        self.step % 4 == 0 && (self.step > 4 || self.id != 1)
    }

    /// This step's record, sent to every recorder: the working proposal, or in a leaderless
    /// phase 0 our value with priority `draw`, which the paper draws at random from 1..H-1
    /// (the caller draws it, so a test can choose it).
    pub fn record(&self, draw: i64) -> (i64, Proposal) {
        let v = if self.leaderless() {
            Proposal {
                priority: draw,
                proposer: self.proposal.proposer,
            }
        } else {
            self.proposal
        };
        (self.step, v)
    }

    /// Algorithm 4, lines 8-21, on one quorum's replies to this step: `Some(None)` once
    /// decided, else `Some` of the next step's record.
    pub fn gather(&mut self, replies: &[Summary], draw: i64) -> Option<Option<(i64, Proposal)>> {
        if self.decided.is_some() || replies.len() != self.quorum {
            return None;
        }
        let best_first = replies.iter().map(|r| r.first).max().flatten();
        let best_prior = replies.iter().map(|r| r.prior).max().flatten();
        if replies.iter().all(|r| r.step == self.step) {
            let phase = self.step % 4;
            if phase == 0
                && replies
                    .iter()
                    .all(|r| r.first.is_some_and(|f| f.priority == self.top))
            {
                self.decided = best_first.map(|p| p.proposer);
                return Some(None);
            }
            if phase == 2 && Some(self.proposal) == best_prior {
                self.decided = Some(self.proposal.proposer);
                return Some(None);
            }
            if phase == 0 {
                self.proposal = best_first?;
            } else if phase == 3 {
                self.proposal = best_prior?;
            }
            self.step += 1;
            return Some(Some(self.record(draw)));
        }
        // Catch up to the highest step a recorder reports, taking the first such reply's
        // first proposal (replies come in recorder order).
        let mut ahead = replies.first()?;
        for r in replies {
            if r.step > ahead.step {
                ahead = r;
            }
        }
        if ahead.step <= self.step {
            return None;
        }
        self.step = ahead.step;
        self.proposal = ahead.first?;
        Some(Some(self.record(draw)))
    }
}
