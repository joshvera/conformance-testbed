//! Multi-Paxos replicating a log of commands, one replica at a time (sans-IO). A replica
//! leads by ballot, its leader proposes commands for slots of the log, and a slot commits
//! once a majority accepts it. Each method takes the messages a step handles and returns
//! the messages it sends; `None` is a refusal, which changes nothing.
//!
//! The model is `specs/multipaxos/multipaxos.spock`, a lifted port of tlaplus/Examples'
//! MultiPaxos-SMR; the method names follow its actions.

/// A command of the replicated state machine: what it writes, if anything.
pub trait Command: Clone + Ord {
    type Value: Clone + Ord;
    fn writes(&self) -> Option<Self::Value>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Empty,
    Preparing,
    Accepting,
    Committed,
}

/// A replica's vote in a slot; ballot 0 is no vote.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Vote<C> {
    pub bal: i64,
    pub cmd: Option<C>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Inst<C> {
    pub status: Status,
    pub cmd: Option<C>,
    pub voted: Vote<C>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Prepare<R> {
    pub src: R,
    pub bal: i64,
}

/// A reply to a prepare: the replica's vote in each slot, slot 1 first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PrepareReply<R, C> {
    pub src: R,
    pub bal: i64,
    pub votes: Vec<Vote<C>>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Accept<R, C> {
    pub src: R,
    pub bal: i64,
    pub slot: i64,
    pub cmd: Option<C>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AcceptReply<R> {
    pub src: R,
    pub bal: i64,
    pub slot: i64,
}

/// A leader's word that a slot committed, with the ballot its command was chosen in: a
/// follower commits only the command it voted for in that ballot.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CommitNotice {
    pub slot: i64,
    pub bal: i64,
}

/// A slot the leader committed: its command, the ballot it was chosen in, and the value the
/// key had before it, which the client is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit<C: Command> {
    pub slot: i64,
    pub bal: i64,
    pub cmd: Option<C>,
    pub before: Option<C::Value>,
}

#[derive(Clone, Debug)]
pub struct Replica<R, C: Command> {
    pub id: R,
    majority: usize,
    pub leader: Option<R>,
    pub kvalue: Option<C::Value>,
    /// The slots up to this one are committed.
    pub commit_up_to: i64,
    pub bal_prepared: i64,
    pub bal_max_known: i64,
    /// Slot 1 first.
    pub insts: Vec<Inst<C>>,
}

impl<R: Clone + Ord, C: Command> Replica<R, C> {
    /// A replica of `replicas` replicas with a log of `slots` slots.
    pub fn new(id: R, replicas: usize, slots: usize) -> Self {
        let empty = Inst {
            status: Status::Empty,
            cmd: None,
            voted: Vote { bal: 0, cmd: None },
        };
        Replica {
            id,
            majority: replicas / 2 + 1,
            leader: None,
            kvalue: None,
            commit_up_to: 0,
            bal_prepared: 0,
            bal_max_known: 0,
            insts: vec![empty; slots],
        }
    }

    fn slot(&self, s: i64) -> Option<&Inst<C>> {
        usize::try_from(s - 1).ok().and_then(|i| self.insts.get(i))
    }

    fn votes(&self) -> Vec<Vote<C>> {
        self.insts.iter().map(|i| i.voted.clone()).collect()
    }

    /// A new ballot's slots: those accepting are preparing again.
    fn prepare_again(&mut self) {
        for inst in &mut self.insts {
            if inst.status == Status::Accepting {
                inst.status = Status::Preparing;
            }
        }
    }

    /// Starts leading in ballot `b`, which no other replica has used: the prepare to send,
    /// and the replica's own reply to it.
    pub fn become_leader(&mut self, b: i64) -> Option<(Prepare<R>, PrepareReply<R, C>)> {
        if self.leader.as_ref() == Some(&self.id) || b <= self.bal_max_known {
            return None;
        }
        self.leader = Some(self.id.clone());
        self.bal_prepared = 0;
        self.bal_max_known = b;
        self.prepare_again();
        let prepare = Prepare {
            src: self.id.clone(),
            bal: b,
        };
        let reply = PrepareReply {
            src: self.id.clone(),
            bal: b,
            votes: self.votes(),
        };
        Some((prepare, reply))
    }

    /// Follows the sender of a prepare in a higher ballot than any this replica knows.
    pub fn on_prepare(&mut self, m: &Prepare<R>) -> Option<PrepareReply<R, C>> {
        if m.bal <= self.bal_max_known {
            return None;
        }
        self.leader = Some(m.src.clone());
        self.bal_max_known = m.bal;
        self.prepare_again();
        Some(PrepareReply {
            src: self.id.clone(),
            bal: m.bal,
            votes: self.votes(),
        })
    }

    /// Once a majority replied to its prepare, the leader's ballot is prepared: each slot a
    /// reply voted in, or that was preparing, accepts the command of the highest vote.
    pub fn on_prepare_replies<'a>(
        &mut self,
        replies: impl IntoIterator<Item = &'a PrepareReply<R, C>>,
    ) -> Option<Vec<Accept<R, C>>>
    where
        R: 'a,
        C: 'a,
    {
        if self.leader.as_ref() != Some(&self.id) || self.bal_prepared != 0 {
            return None;
        }
        let prs: Vec<&PrepareReply<R, C>> = replies
            .into_iter()
            .filter(|m| m.bal == self.bal_max_known)
            .collect();
        if prs.len() < self.majority {
            return None;
        }
        let mut accepts = vec![];
        for (i, inst) in self.insts.iter_mut().enumerate() {
            let peak = prs
                .iter()
                .map(|pr| &pr.votes[i])
                .filter(|v| v.bal > 0)
                .max_by_key(|v| v.bal)
                .and_then(|v| v.cmd.clone());
            let accepting = inst.status == Status::Preparing
                || (inst.status == Status::Empty && peak.is_some());
            if accepting {
                inst.status = Status::Accepting;
            }
            inst.cmd = peak;
            if inst.status == Status::Accepting {
                accepts.push(Accept {
                    src: self.id.clone(),
                    bal: self.bal_max_known,
                    slot: i as i64 + 1,
                    cmd: inst.cmd.clone(),
                });
            }
        }
        self.bal_prepared = self.bal_max_known;
        Some(accepts)
    }

    /// Proposes the first pending command not already in a slot, in the first empty slot.
    pub fn take_request(&mut self, pending: &[C]) -> Option<(Accept<R, C>, AcceptReply<R>, C)> {
        if self.leader.as_ref() != Some(&self.id) || self.bal_prepared != self.bal_max_known {
            return None;
        }
        let i = self.insts.iter().position(|i| i.status == Status::Empty)?;
        let c = pending
            .iter()
            .find(|c| !self.insts.iter().any(|i| i.cmd.as_ref() == Some(c)))?
            .clone();
        let bal = self.bal_prepared;
        self.insts[i] = Inst {
            status: Status::Accepting,
            cmd: Some(c.clone()),
            voted: Vote {
                bal,
                cmd: Some(c.clone()),
            },
        };
        let slot = i as i64 + 1;
        let accept = Accept {
            src: self.id.clone(),
            bal,
            slot,
            cmd: Some(c.clone()),
        };
        let reply = AcceptReply {
            src: self.id.clone(),
            bal,
            slot,
        };
        Some((accept, reply, c))
    }

    /// Votes for an accept in a ballot at least as high as any it knows, and higher than its
    /// vote in that slot.
    pub fn on_accept(&mut self, m: &Accept<R, C>) -> Option<AcceptReply<R>> {
        let voted = self.slot(m.slot)?.voted.bal;
        if m.bal < self.bal_max_known || m.bal <= voted {
            return None;
        }
        self.leader = Some(m.src.clone());
        self.bal_max_known = m.bal;
        let vote = Vote {
            bal: m.bal,
            cmd: m.cmd.clone(),
        };
        self.insts[(m.slot - 1) as usize] = Inst {
            status: Status::Accepting,
            cmd: m.cmd.clone(),
            voted: vote,
        };
        Some(AcceptReply {
            src: self.id.clone(),
            bal: m.bal,
            slot: m.slot,
        })
    }

    /// The next slot to commit, if it is accepting.
    fn next_accepting(&self) -> Option<i64> {
        let s = self.commit_up_to + 1;
        (self.slot(s)?.status == Status::Accepting).then_some(s)
    }

    fn commit(&mut self, s: i64) -> Commit<C> {
        let inst = &mut self.insts[(s - 1) as usize];
        inst.status = Status::Committed;
        let cmd = inst.cmd.clone();
        let before = self.kvalue.clone();
        if let Some(w) = cmd.as_ref().and_then(Command::writes) {
            self.kvalue = Some(w);
        }
        self.commit_up_to = s;
        Commit {
            slot: s,
            bal: self.bal_prepared,
            cmd,
            before,
        }
    }

    /// Commits the next slot once a majority accepted it in the leader's prepared ballot.
    pub fn on_accept_replies<'a>(
        &mut self,
        replies: impl IntoIterator<Item = &'a AcceptReply<R>>,
    ) -> Option<Commit<C>>
    where
        R: 'a,
    {
        if self.leader.as_ref() != Some(&self.id) || self.bal_prepared != self.bal_max_known {
            return None;
        }
        let s = self.next_accepting()?;
        let votes = replies
            .into_iter()
            .filter(|m| m.slot == s && m.bal == self.bal_prepared)
            .count();
        if votes < self.majority {
            return None;
        }
        Some(self.commit(s))
    }

    /// A follower commits the next slot once the leader says it committed in the ballot of
    /// the follower's vote there, and commits the command it voted for.
    pub fn on_commit_notice(
        &mut self,
        notices: &std::collections::BTreeSet<CommitNotice>,
    ) -> Option<()> {
        if self.leader.as_ref() == Some(&self.id) {
            return None;
        }
        let s = self.next_accepting()?;
        let voted = self.slot(s)?.voted.clone();
        let notice = CommitNotice {
            slot: s,
            bal: voted.bal,
        };
        if !notices.contains(&notice) {
            return None;
        }
        self.insts[(s - 1) as usize].cmd = voted.cmd;
        self.commit(s);
        Some(())
    }
}
