//! A driver for `consensus::multipaxos` against `specs/multipaxos/multipaxos.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/multipaxos/multipaxos.spock --model small --lang rust`
//! (a test checks it is current). The driver plays the environment (module `environment`):
//! the network, which holds the messages ever sent, the ballot numbers leaders draw, and the
//! client, with its pending requests and what it saw. Every refusal the environment doesn't
//! make comes from the implementation. It observes the replicas by asking them, never from
//! the model.

#[rustfmt::skip]
pub mod generated;

use consensus::multipaxos as mp;
use environment::Environment;
use generated::{
    Accept, AcceptReply, Applied, Command, DriverError, Event, Inst, Map, Node, Observation,
    Prepare, PrepareReply, Replica, SpockOption, State, Status, Vote, Write,
};

/// What the model assumes of the world around the replicas, which the driver plays and the
/// implementation can't check: a message is delivered only once sent, and no two leaders
/// draw the same ballot (the spec's `!any m in self.prepares { m.bal == b }`, standing for
/// ballots partitioned among replicas). Refusals here are the environment's, made before the
/// implementation sees the input; the model refuses the same inputs.
pub mod environment {
    use std::collections::BTreeSet;

    use super::generated::{
        Accept, AcceptReply, Command, CommitNotice, Event, Prepare, PrepareReply,
    };

    #[derive(Clone, Default)]
    pub struct Environment {
        pub prepares: BTreeSet<Prepare>,
        pub prepare_replies: BTreeSet<PrepareReply>,
        pub accepts: BTreeSet<Accept>,
        pub accept_replies: BTreeSet<AcceptReply>,
        pub commit_notices: BTreeSet<CommitNotice>,
        /// The client's requests not yet committed.
        pub pending: Vec<Command>,
        /// What the client saw, each event once.
        pub observed: Vec<Event>,
    }

    impl Environment {
        /// Why no leader may draw ballot `b`, if none may: a prepare for it was sent.
        pub fn ballot_taken(&self, b: i64) -> Option<String> {
            self.prepares
                .iter()
                .any(|m| m.bal == b)
                .then(|| format!("ballot {b} is taken"))
        }

        /// Why `m` can't be delivered, if it can't.
        pub fn undeliverable_prepare(&self, m: &Prepare) -> Option<String> {
            (!self.prepares.contains(m)).then(|| format!("no prepare {m:?} to deliver"))
        }

        /// Why `m` can't be delivered, if it can't.
        pub fn undeliverable_accept(&self, m: &Accept) -> Option<String> {
            (!self.accepts.contains(m)).then(|| format!("no accept {m:?} to deliver"))
        }

        /// The client saw `e`, once.
        pub fn see(&mut self, e: Event) {
            if !self.observed.contains(&e) {
                self.observed.push(e);
            }
        }
    }
}

impl mp::Command for Command {
    type Value = Write;
    fn writes(&self) -> Option<Write> {
        match self {
            Command::Put(w) => Some(w.clone()),
            Command::Get(_) => None,
        }
    }
}

type Impl = mp::Replica<Replica, Command>;

#[derive(Clone)]
pub struct MultiPaxos {
    replicas: Vec<Impl>,
    env: Environment,
}

fn opt<T>(o: SpockOption<T>) -> Option<T> {
    match o {
        SpockOption::Some(v) => Some(v),
        SpockOption::None => None,
    }
}

fn vote_out(v: &mp::Vote<Command>) -> Vote {
    Vote {
        bal: v.bal,
        cmd: v.cmd.clone().into(),
    }
}

fn vote_in(v: &Vote) -> mp::Vote<Command> {
    mp::Vote {
        bal: v.bal,
        cmd: opt(v.cmd.clone()),
    }
}

fn reply_out(m: mp::PrepareReply<Replica, Command>) -> PrepareReply {
    PrepareReply {
        src: m.src,
        bal: m.bal,
        votes: m
            .votes
            .iter()
            .enumerate()
            .map(|(i, v)| (i as i64 + 1, vote_out(v)))
            .collect(),
    }
}

fn reply_in(m: &PrepareReply) -> mp::PrepareReply<Replica, Command> {
    mp::PrepareReply {
        src: m.src.clone(),
        bal: m.bal,
        votes: m.votes.0.values().map(vote_in).collect(),
    }
}

fn accept_out(m: mp::Accept<Replica, Command>) -> Accept {
    Accept {
        src: m.src,
        bal: m.bal,
        slot: m.slot,
        cmd: m.cmd.into(),
    }
}

fn accept_reply_in(m: &AcceptReply) -> mp::AcceptReply<Replica> {
    mp::AcceptReply {
        src: m.src.clone(),
        bal: m.bal,
        slot: m.slot,
    }
}

fn accept_reply_out(m: mp::AcceptReply<Replica>) -> AcceptReply {
    AcceptReply {
        src: m.src,
        bal: m.bal,
        slot: m.slot,
    }
}

impl MultiPaxos {
    /// A replica the model names; any other is the driver's error.
    fn replica(&mut self, r: &Replica) -> Result<&mut Impl, DriverError> {
        self.replicas
            .iter_mut()
            .find(|x| &x.id == r)
            .ok_or_else(|| DriverError::Broken(format!("no replica {r:?}")))
    }
}

fn refused(why: String) -> Result<Applied, DriverError> {
    Ok(Applied::Refused(why))
}

impl generated::Driver for MultiPaxos {
    fn init(state: &State) -> Result<Self, DriverError> {
        let ids: Vec<Replica> = state.node.0.keys().cloned().collect();
        let slots = state.pending.len();
        Ok(MultiPaxos {
            replicas: ids
                .iter()
                .map(|r| mp::Replica::new(r.clone(), ids.len(), slots))
                .collect(),
            env: Environment {
                pending: state.pending.clone(),
                ..Environment::default()
            },
        })
    }

    fn become_leader(&mut self, r: Replica, b: i64) -> Result<Applied, DriverError> {
        if let Some(why) = self.env.ballot_taken(b) {
            return refused(why);
        }
        let Some((prepare, reply)) = self.replica(&r)?.become_leader(b) else {
            return refused(format!("{r:?} refused to lead ballot {b}"));
        };
        self.env.prepares.insert(Prepare {
            src: prepare.src,
            bal: prepare.bal,
        });
        self.env.prepare_replies.insert(reply_out(reply));
        Ok(Applied::Took)
    }

    fn handle_prepare(&mut self, r: Replica, m: Prepare) -> Result<Applied, DriverError> {
        if let Some(why) = self.env.undeliverable_prepare(&m) {
            return refused(why);
        }
        let prepare = mp::Prepare {
            src: m.src.clone(),
            bal: m.bal,
        };
        let Some(reply) = self.replica(&r)?.on_prepare(&prepare) else {
            return refused(format!("{r:?} refused {m:?}"));
        };
        self.env.prepare_replies.insert(reply_out(reply));
        Ok(Applied::Took)
    }

    fn handle_prepare_replies(&mut self, r: Replica) -> Result<Applied, DriverError> {
        let replies: Vec<_> = self.env.prepare_replies.iter().map(reply_in).collect();
        let Some(accepts) = self.replica(&r)?.on_prepare_replies(&replies) else {
            return refused(format!("{r:?} can't prepare its ballot"));
        };
        self.env.accepts.extend(accepts.into_iter().map(accept_out));
        Ok(Applied::Took)
    }

    fn take_new_request(&mut self, r: Replica) -> Result<Applied, DriverError> {
        let pending = self.env.pending.clone();
        let Some((accept, reply, c)) = self.replica(&r)?.take_request(&pending) else {
            return refused(format!("{r:?} took no request"));
        };
        self.env.accepts.insert(accept_out(accept));
        self.env.accept_replies.insert(accept_reply_out(reply));
        self.env.see(Event::Req { cmd: Box::new(c) });
        Ok(Applied::Took)
    }

    fn handle_accept(&mut self, r: Replica, m: Accept) -> Result<Applied, DriverError> {
        if let Some(why) = self.env.undeliverable_accept(&m) {
            return refused(why);
        }
        let accept = mp::Accept {
            src: m.src.clone(),
            bal: m.bal,
            slot: m.slot,
            cmd: opt(m.cmd.clone()),
        };
        let Some(reply) = self.replica(&r)?.on_accept(&accept) else {
            return refused(format!("{r:?} refused {m:?}"));
        };
        self.env.accept_replies.insert(accept_reply_out(reply));
        Ok(Applied::Took)
    }

    fn handle_accept_replies(&mut self, r: Replica) -> Result<Applied, DriverError> {
        let replies: Vec<_> = self
            .env
            .accept_replies
            .iter()
            .map(accept_reply_in)
            .collect();
        let Some(commit) = self.replica(&r)?.on_accept_replies(&replies) else {
            return refused(format!("{r:?} committed nothing"));
        };
        if let Some(c) = &commit.cmd {
            self.env.pending.retain(|p| p != c);
        }
        self.env.see(Event::Ack {
            cmd: commit.cmd.into(),
            val: commit.before.into(),
        });
        self.env.commit_notices.insert(generated::CommitNotice {
            slot: commit.slot,
            bal: commit.bal,
        });
        Ok(Applied::Took)
    }

    fn handle_commit_notice(&mut self, r: Replica) -> Result<Applied, DriverError> {
        let notices = self
            .env
            .commit_notices
            .iter()
            .map(|n| mp::CommitNotice {
                slot: n.slot,
                bal: n.bal,
            })
            .collect();
        match self.replica(&r)?.on_commit_notice(&notices) {
            Some(()) => Ok(Applied::Took),
            None => refused(format!("{r:?} committed nothing")),
        }
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let status = |s: mp::Status| match s {
            mp::Status::Empty => Status::Empty,
            mp::Status::Preparing => Status::Preparing,
            mp::Status::Accepting => Status::Accepting,
            mp::Status::Committed => Status::Committed,
        };
        let node: Map<Replica, Node> = self
            .replicas
            .iter()
            .map(|x| {
                let insts = x
                    .insts
                    .iter()
                    .enumerate()
                    .map(|(i, inst)| {
                        let inst = Inst {
                            status: status(inst.status),
                            cmd: inst.cmd.clone().into(),
                            voted: vote_out(&inst.voted),
                        };
                        (i as i64 + 1, inst)
                    })
                    .collect();
                let node = Node {
                    leader: x.leader.clone().into(),
                    kvalue: x.kvalue.clone().into(),
                    commit_up_to: x.commit_up_to,
                    bal_prepared: x.bal_prepared,
                    bal_max_known: x.bal_max_known,
                    insts,
                };
                (x.id.clone(), node)
            })
            .collect();
        let env = &self.env;
        Ok(Observation {
            prepares: Some(env.prepares.clone()),
            prepare_replies: Some(env.prepare_replies.clone()),
            accepts: Some(env.accepts.clone()),
            accept_replies: Some(env.accept_replies.clone()),
            commit_notices: Some(env.commit_notices.clone()),
            node: Some(node),
            pending: Some(env.pending.clone()),
            observed: Some(env.observed.clone()),
        })
    }
}
