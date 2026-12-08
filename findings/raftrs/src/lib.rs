//! A small synchronous cluster driver for raft-rs, built on the public `RawNode` API only.
//!
//! Each node owns a `MemStorage`. `handle_ready` processes one `Ready` the way the raft-rs
//! examples do: send messages, persist the snapshot, entries and hard state, apply committed
//! entries (conf changes through `RawNode::apply_conf_change`), then `advance`. Messages wait
//! in one FIFO queue until `deliver` steps them into their targets.

use std::collections::{BTreeMap, VecDeque};

use protobuf::Message as PbMessage;
use raft::eraftpb::{ConfChange, ConfChangeSingle, ConfChangeType, ConfChangeV2, ConfState, Entry, EntryType, Message};
use raft::storage::MemStorage;
use raft_proto::ConfChangeI;
use raft::{Config, RawNode, StateRole};
use slog::{o, Discard, Logger};

pub struct Cluster {
    pub nodes: BTreeMap<u64, RawNode<MemStorage>>,
    pub queue: VecDeque<Message>,
}

pub fn config(id: u64) -> Config {
    Config {
        id,
        election_tick: 10,
        heartbeat_tick: 1,
        max_inflight_msgs: 256,
        ..Default::default()
    }
}

impl Cluster {
    /// A cluster of `voters` and `learners`, every node configured by `tweak`.
    pub fn new(voters: &[u64], learners: &[u64], tweak: impl Fn(&mut Config)) -> Cluster {
        let logger = Logger::root(Discard, o!());
        let mut nodes = BTreeMap::new();
        for &id in voters.iter().chain(learners) {
            let cs = ConfState::from((voters.to_vec(), learners.to_vec()));
            let storage = MemStorage::new_with_conf_state(cs);
            let mut cfg = config(id);
            tweak(&mut cfg);
            nodes.insert(id, RawNode::new(&cfg, storage, &logger).unwrap());
        }
        Cluster {
            nodes,
            queue: VecDeque::new(),
        }
    }

    pub fn node(&mut self, id: u64) -> &mut RawNode<MemStorage> {
        self.nodes.get_mut(&id).unwrap()
    }

    /// Processes one Ready of node `id`; returns false if it had none.
    pub fn handle_ready(&mut self, id: u64) -> bool {
        let rn = self.nodes.get_mut(&id).unwrap();
        if !rn.has_ready() {
            return false;
        }
        let store = rn.raft.raft_log.store.clone();
        let mut rd = rn.ready();
        self.queue.extend(rd.take_messages());
        if !rd.snapshot().is_empty() {
            store.wl().apply_snapshot(rd.snapshot().clone()).unwrap();
        }
        store.wl().append(rd.entries()).unwrap();
        if let Some(hs) = rd.hs() {
            store.wl().set_hardstate(hs.clone());
        }
        self.queue.extend(rd.take_persisted_messages());
        apply(rn, &store, rd.take_committed_entries());
        let mut light = rn.advance(rd);
        if let Some(commit) = light.commit_index() {
            store.wl().mut_hard_state().set_commit(commit);
        }
        self.queue.extend(light.take_messages());
        apply(rn, &store, light.take_committed_entries());
        rn.advance_apply();
        true
    }

    /// Steps every queued message into its target, dropping messages to absent nodes and
    /// those `keep` rejects. Step errors (a dropped forwarded proposal, say) are ignored.
    pub fn deliver_if(&mut self, keep: impl Fn(&Message) -> bool) {
        for m in std::mem::take(&mut self.queue) {
            if !keep(&m) {
                continue;
            }
            if let Some(rn) = self.nodes.get_mut(&m.to) {
                let _ = rn.step(m);
            }
        }
    }

    pub fn deliver(&mut self) {
        self.deliver_if(|_| true);
    }

    /// Readies and deliveries until nothing moves (bounded).
    pub fn stabilize(&mut self) {
        for _ in 0..1000 {
            let ids: Vec<u64> = self.nodes.keys().copied().collect();
            let mut moved = false;
            for id in ids {
                moved |= self.handle_ready(id);
            }
            if self.queue.is_empty() && !moved {
                return;
            }
            self.deliver();
        }
        panic!("cluster did not stabilize");
    }

    pub fn tick_all(&mut self, n: usize) {
        for _ in 0..n {
            for rn in self.nodes.values_mut() {
                rn.tick();
            }
            self.stabilize();
        }
    }

    pub fn elect(&mut self, id: u64) {
        self.node(id).campaign().unwrap();
        self.stabilize();
        assert_eq!(self.node(id).raft.state, StateRole::Leader);
    }

    pub fn leaders(&self) -> Vec<u64> {
        self.nodes
            .iter()
            .filter(|(_, rn)| rn.raft.state == StateRole::Leader)
            .map(|(id, _)| *id)
            .collect()
    }
}

fn apply(rn: &mut RawNode<MemStorage>, store: &MemStorage, entries: Vec<Entry>) {
    for e in entries {
        let cc = match e.get_entry_type() {
            EntryType::EntryConfChange => {
                let mut cc = ConfChange::default();
                cc.merge_from_bytes(e.get_data()).unwrap();
                cc.into_v2()
            }
            EntryType::EntryConfChangeV2 => {
                let mut cc = ConfChangeV2::default();
                cc.merge_from_bytes(e.get_data()).unwrap();
                cc
            }
            EntryType::EntryNormal => continue,
        };
        let cs = rn.apply_conf_change(&cc).unwrap();
        store.wl().set_conf_state(cs);
    }
}

fn single(ty: ConfChangeType, id: u64) -> ConfChangeV2 {
    let mut s = ConfChangeSingle::default();
    s.set_change_type(ty);
    s.node_id = id;
    let mut cc = ConfChangeV2::default();
    cc.mut_changes().push(s);
    cc
}

pub fn remove_node(id: u64) -> ConfChangeV2 {
    single(ConfChangeType::RemoveNode, id)
}

pub fn add_learner(id: u64) -> ConfChangeV2 {
    single(ConfChangeType::AddLearnerNode, id)
}

/// The message of a caught panic.
pub fn panic_text(err: &Box<dyn std::any::Any + Send>) -> String {
    err.downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}
