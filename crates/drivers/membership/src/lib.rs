//! Two implementations of `membership.spock`, for the controls of `spock check --cover
//! negated-guards` (vrai-lang/vrai#418). They differ in one line: whether `campaign` refuses a
//! node that is no member and not the leader, as the model's guard says. The model is the
//! contract; nothing here is generated from it.

use serde_json::{Value, json};

/// Nodes 0 and 1: the model's `Node = 0..2`.
const NODES: usize = 2;

/// Whether the implementation keeps the guard the model states on `campaign`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    Enforced,
    Omitted,
}

/// What an input did.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    Took,
    Refused(&'static str),
}

#[derive(Clone, Debug)]
pub struct Membership {
    member: [bool; NODES],
    leader: usize,
    /// The node `save` last wrote to the disk.
    last: usize,
    guard: Guard,
}

impl Membership {
    pub fn start(guard: Guard) -> Self {
        Self {
            member: [true; NODES],
            leader: 0,
            last: 0,
            guard,
        }
    }

    pub fn remove(&mut self, n: usize) -> Applied {
        match self.member.get_mut(n) {
            Some(member) if *member => {
                *member = false;
                Applied::Took
            }
            Some(_) => Applied::Refused("not a member"),
            None => Applied::Refused("no such node"),
        }
    }

    /// Becomes the leader and saves, unless the guard refuses first: a refusal saves nothing.
    pub fn campaign(&mut self, n: usize) -> Applied {
        let Some(&member) = self.member.get(n) else {
            return Applied::Refused("no such node");
        };
        if self.guard == Guard::Enforced && !(member || self.leader == n) {
            return Applied::Refused("neither a member nor the leader");
        }
        self.leader = n;
        self.last = n;
        Applied::Took
    }

    /// The model's `State` as `spock trace` reads it.
    pub fn observe(&self) -> Value {
        json!({
            "member": self.member.iter().enumerate().map(|(n, m)| json!([n, m])).collect::<Vec<_>>(),
            "leader": self.leader,
            "disk": {"last": self.last},
        })
    }
}
