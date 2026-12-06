//! A driver for `consensus::multipaxos` against `specs/multipaxos/multipaxos.spock`'s `small`.
//!
//! `generated.rs` is `spock types specs/multipaxos/multipaxos.spock --model small --lang rust`
//! (a test checks it is current). The driver plays the network and the client: it holds the
//! messages ever sent, the client's pending requests and what the client saw, and delivers
//! what each step names. It observes the replicas by asking them, never from the model.

#[rustfmt::skip]
pub mod generated;

use std::collections::BTreeSet;

use consensus::multipaxos as mp;
use generated::{
    Accept, AcceptReply, Command, Event, Inst, Map, Node, Observation, Prepare, PrepareReply,
    Replica, SpockOption, State, Status, Vote, Write,
};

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
    prepares: BTreeSet<Prepare>,
    prepare_replies: BTreeSet<PrepareReply>,
    accepts: BTreeSet<Accept>,
    accept_replies: BTreeSet<AcceptReply>,
    commit_notices: BTreeSet<generated::CommitNotice>,
    pending: Vec<Command>,
    observed: Vec<Event>,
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
    fn replica(&mut self, r: &Replica) -> Result<&mut Impl, String> {
        self.replicas
            .iter_mut()
            .find(|x| &x.id == r)
            .ok_or_else(|| format!("no replica {r:?}"))
    }

    /// The client saw `e`, once.
    fn see(&mut self, e: Event) {
        if !self.observed.contains(&e) {
            self.observed.push(e);
        }
    }
}

impl generated::Driver for MultiPaxos {
    type Error = String;

    fn init(state: &State) -> Result<Self, String> {
        let ids: Vec<Replica> = state.node.0.keys().cloned().collect();
        let slots = state.pending.len();
        Ok(MultiPaxos {
            replicas: ids
                .iter()
                .map(|r| mp::Replica::new(r.clone(), ids.len(), slots))
                .collect(),
            prepares: BTreeSet::new(),
            prepare_replies: BTreeSet::new(),
            accepts: BTreeSet::new(),
            accept_replies: BTreeSet::new(),
            commit_notices: BTreeSet::new(),
            pending: state.pending.clone(),
            observed: vec![],
        })
    }

    fn become_leader(&mut self, r: Replica, b: i64) -> Result<(), String> {
        if self.prepares.iter().any(|m| m.bal == b) {
            return Err(format!("ballot {b} is taken"));
        }
        let (prepare, reply) = self
            .replica(&r)?
            .become_leader(b)
            .ok_or_else(|| format!("{r:?} refused to lead ballot {b}"))?;
        self.prepares.insert(Prepare {
            src: prepare.src,
            bal: prepare.bal,
        });
        self.prepare_replies.insert(reply_out(reply));
        Ok(())
    }

    fn handle_prepare(&mut self, r: Replica, m: Prepare) -> Result<(), String> {
        if !self.prepares.contains(&m) {
            return Err(format!("no prepare {m:?} to deliver"));
        }
        let prepare = mp::Prepare {
            src: m.src.clone(),
            bal: m.bal,
        };
        let reply = self
            .replica(&r)?
            .on_prepare(&prepare)
            .ok_or_else(|| format!("{r:?} refused {m:?}"))?;
        self.prepare_replies.insert(reply_out(reply));
        Ok(())
    }

    fn handle_prepare_replies(&mut self, r: Replica) -> Result<(), String> {
        let replies: Vec<_> = self.prepare_replies.iter().map(reply_in).collect();
        let accepts = self
            .replica(&r)?
            .on_prepare_replies(&replies)
            .ok_or_else(|| format!("{r:?} can't prepare its ballot"))?;
        self.accepts.extend(accepts.into_iter().map(accept_out));
        Ok(())
    }

    fn take_new_request(&mut self, r: Replica) -> Result<(), String> {
        let pending = self.pending.clone();
        let (accept, reply, c) = self
            .replica(&r)?
            .take_request(&pending)
            .ok_or_else(|| format!("{r:?} took no request"))?;
        self.accepts.insert(accept_out(accept));
        self.accept_replies.insert(accept_reply_out(reply));
        self.see(Event::Req { cmd: Box::new(c) });
        Ok(())
    }

    fn handle_accept(&mut self, r: Replica, m: Accept) -> Result<(), String> {
        if !self.accepts.contains(&m) {
            return Err(format!("no accept {m:?} to deliver"));
        }
        let accept = mp::Accept {
            src: m.src.clone(),
            bal: m.bal,
            slot: m.slot,
            cmd: opt(m.cmd.clone()),
        };
        let reply = self
            .replica(&r)?
            .on_accept(&accept)
            .ok_or_else(|| format!("{r:?} refused {m:?}"))?;
        self.accept_replies.insert(accept_reply_out(reply));
        Ok(())
    }

    fn handle_accept_replies(&mut self, r: Replica) -> Result<(), String> {
        let replies: Vec<_> = self.accept_replies.iter().map(accept_reply_in).collect();
        let commit = self
            .replica(&r)?
            .on_accept_replies(&replies)
            .ok_or_else(|| format!("{r:?} committed nothing"))?;
        if let Some(c) = &commit.cmd {
            self.pending.retain(|p| p != c);
        }
        self.see(Event::Ack {
            cmd: commit.cmd.into(),
            val: commit.before.into(),
        });
        self.commit_notices.insert(generated::CommitNotice {
            slot: commit.slot,
            bal: commit.bal,
        });
        Ok(())
    }

    fn handle_commit_notice(&mut self, r: Replica) -> Result<(), String> {
        let notices = self
            .commit_notices
            .iter()
            .map(|n| mp::CommitNotice {
                slot: n.slot,
                bal: n.bal,
            })
            .collect();
        self.replica(&r)?
            .on_commit_notice(&notices)
            .ok_or_else(|| format!("{r:?} committed nothing"))
    }

    fn observe(&self) -> Observation {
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
        Observation {
            prepares: Some(self.prepares.clone()),
            prepare_replies: Some(self.prepare_replies.clone()),
            accepts: Some(self.accepts.clone()),
            accept_replies: Some(self.accept_replies.clone()),
            commit_notices: Some(self.commit_notices.clone()),
            node: Some(node),
            pending: Some(self.pending.clone()),
            observed: Some(self.observed.clone()),
        }
    }
}
