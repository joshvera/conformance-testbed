//! Arm A instrumentation for the raft-rs experiment (conformance-testbed, not upstream):
//! with `SPOCK_TRACE_DIR` set, each `Network` logs what it does as a `spock trace` run of
//! `specs/raftrs/raftrs.spock`: its first line the nodes' states, then one line per input a
//! test sends through `Network::send` (MsgHup is `campaign`, MsgBeat `beat`, a test's own
//! MsgPropose `propose`, its MsgTransferLeader `transfer`), per message delivered
//! (`deliver`), and per message the network's filters lose (`drop`), each with every node's
//! state and the messages in flight after it. A test that changes a node any other way (a
//! tick, a direct call) logs nothing for it, so its run no longer matches; under the trace
//! coverage rules only runs that match count. A file `NAME.meta.json` beside each run names
//! the configuration and the model for it, or why none fits.

use std::collections::BTreeMap;
use std::cell::Cell;

use raft::eraftpb::{Message, MessageType};
use raft::{ProgressState, StateRole};
use serde_json::{json, Value};

use crate::Interface;

thread_local! {
    /// Networks made so far on this thread: each test runs on its own thread, so a run's
    /// name, its test and this count, is the same from one run of the suite to the next.
    static RUNS: Cell<usize> = const { Cell::new(0) };
}

fn node(id: u64) -> Value {
    json!(format!("n{id}"))
}

fn opt(id: u64) -> Value {
    if id == raft::INVALID_ID {
        json!("None")
    } else {
        json!({ "Some": node(id) })
    }
}

fn kind(t: MessageType) -> Option<&'static str> {
    Some(match t {
        MessageType::MsgRequestVote => "MsgRequestVote",
        MessageType::MsgRequestVoteResponse => "MsgRequestVoteResponse",
        MessageType::MsgRequestPreVote => "MsgRequestPreVote",
        MessageType::MsgRequestPreVoteResponse => "MsgRequestPreVoteResponse",
        MessageType::MsgAppend => "MsgAppend",
        MessageType::MsgAppendResponse => "MsgAppendResponse",
        MessageType::MsgTimeoutNow => "MsgTimeoutNow",
        MessageType::MsgTransferLeader => "MsgTransferLeader",
        MessageType::MsgHeartbeat => "MsgHeartbeat",
        MessageType::MsgHeartbeatResponse => "MsgHeartbeatResponse",
        MessageType::MsgPropose => "MsgPropose",
        _ => return None,
    })
}

/// What the model sees of a message, or None for a kind it has none for.
pub fn seen(m: &Message) -> Option<Value> {
    Some(json!({
        "kind": kind(m.get_msg_type())?,
        "from": node(m.from),
        "to": node(m.to),
        "term": m.term,
        "log_term": m.log_term,
        "index": m.index,
        "entries": m.entries.iter().map(|e| e.term).collect::<Vec<_>>(),
        "commit": m.commit,
        "commit_term": m.commit_term,
        "reject": m.reject,
        "reject_hint": m.reject_hint,
        "transfer": m.context.as_ref() == raft::CAMPAIGN_TRANSFER,
        "priority": m.priority,
    }))
}

fn observe_node(id: u64, p: &Interface) -> Value {
    let r = p.raft.as_ref().unwrap();
    let log: Vec<u64> = (1..=r.raft_log.last_index())
        .map(|i| r.raft_log.term(i).unwrap_or(0))
        .collect();
    let role = match r.state {
        StateRole::Follower => "Follower",
        StateRole::PreCandidate => "PreCandidate",
        StateRole::Candidate => "Candidate",
        StateRole::Leader => "Leader",
    };
    let mut votes: Vec<(u64, bool)> = r.prs().votes().iter().map(|(v, g)| (*v, *g)).collect();
    votes.sort();
    let mut prs = vec![];
    if r.state == StateRole::Leader {
        let mut ids: Vec<u64> = r.prs().iter().map(|(i, _)| *i).filter(|i| *i != id).collect();
        ids.sort();
        for i in ids {
            let pr = r.prs().get(i).unwrap();
            let state = match pr.state {
                ProgressState::Probe => "Probe",
                ProgressState::Replicate => "Replicate",
                ProgressState::Snapshot => "Snapshot",
            };
            prs.push(json!([node(i), {
                "matched": pr.matched, "next_idx": pr.next_idx, "state": state, "paused": pr.paused,
            }]));
        }
    }
    json!({
        "term": r.term,
        "vote": opt(r.vote),
        "role": role,
        "leader": opt(r.leader_id),
        "lead_transferee": r.lead_transferee.map_or(json!("None"), |t| json!({ "Some": node(t) })),
        "log": log,
        "commit": r.raft_log.committed,
        "votes": votes.into_iter().map(|(v, g)| json!([node(v), g])).collect::<Vec<_>>(),
        "prs": prs,
    })
}

/// One network's run.
pub struct Tracer {
    name: String,
    dir: std::path::PathBuf,
    lines: Vec<Value>,
    /// The messages in flight, as the model sees them, with how many copies.
    net: BTreeMap<String, (Value, usize)>,
    /// Why the run can't match the model, if it can't (an unmodelled message kind).
    broken: Option<String>,
    meta: Value,
}

impl Tracer {
    /// A tracer for `peers`, or None without `SPOCK_TRACE_DIR`.
    pub fn new(
        peers: &std::collections::HashMap<u64, Interface>,
        config: &raft::Config,
    ) -> Option<Tracer> {
        let dir = std::path::PathBuf::from(std::env::var_os("SPOCK_TRACE_DIR")?);
        let test = std::thread::current().name().unwrap_or("main").replace("::", "__");
        let k = RUNS.with(|c| {
            let k = c.get();
            c.set(k + 1);
            k
        });
        let name = format!("{test}-{k}");
        let n = peers.len() as u64;
        let mut why = None;
        let (mut pre_vote, mut check_quorum) = (None, false);
        // The network's config: peers made by the test itself are taken to forward too.
        let forward = !config.disable_proposal_forwarding;
        let mut prio = true;
        for id in 1..=n {
            match peers.get(&id).and_then(|p| p.raft.as_ref()) {
                None => why = Some("a peer has no Raft (NOP_STEPPER)".to_string()),
                Some(r) => {
                    if *pre_vote.get_or_insert(r.pre_vote) != r.pre_vote {
                        why = Some("peers differ in pre_vote".into());
                    }
                    check_quorum |= r.check_quorum;
                    prio &= r.priority == 0;
                    if r.max_msg_size != raft::NO_LIMIT || r.max_inflight < 256 {
                        why = Some("messages or inflights are limited".into());
                    }
                }
            }
        }
        if check_quorum {
            why = Some("check_quorum is on".into());
        }
        if !forward {
            why = Some("proposal forwarding is off".into());
        }
        if !prio {
            why = Some("a peer has a priority".into());
        }
        let model = match (n, pre_vote) {
            _ if why.is_some() => None,
            (3, Some(false)) => Some("tests3"),
            (3, Some(true)) => Some("tests3_pre_vote"),
            (5, Some(false)) => Some("tests5"),
            (5, Some(true)) => Some("tests5_pre_vote"),
            _ => {
                why = Some(format!("{n} peers"));
                None
            }
        };
        let meta = json!({ "test": test, "nodes": n, "pre_vote": pre_vote, "model": model, "unmodelled": why });
        let mut t = Tracer { name, dir, lines: vec![], net: BTreeMap::new(), broken: None, meta };
        if model.is_some() {
            let state = t.state(peers);
            t.lines.push(json!({ "state": state }));
        }
        Some(t)
    }

    fn modelled(&self) -> bool {
        self.meta["model"].is_string()
    }

    fn state(&self, peers: &std::collections::HashMap<u64, Interface>) -> Value {
        let mut ids: Vec<u64> = peers.keys().cloned().collect();
        ids.sort();
        let nodes: Vec<Value> = ids.iter().map(|i| json!([node(*i), observe_node(*i, &peers[i])])).collect();
        let net: Vec<Value> = self.net.values().map(|(v, _)| v.clone()).collect();
        json!({ "node": nodes, "net": net })
    }

    fn line(&mut self, action: &str, args: Value, peers: &std::collections::HashMap<u64, Interface>) {
        if !self.modelled() || self.broken.is_some() {
            return;
        }
        let state = self.state(peers);
        self.lines.push(json!({ "action": action, "args": args, "state": state }));
    }

    /// Messages a node sent: now in flight.
    pub fn sent(&mut self, msgs: &[Message]) {
        for m in msgs {
            match seen(m) {
                Some(v) => self.net.entry(v.to_string()).or_insert((v, 0)).1 += 1,
                None => {
                    if self.broken.is_none() {
                        self.broken = Some(format!("a node sent {:?}", m.get_msg_type()));
                    }
                }
            }
        }
    }

    fn take(&mut self, m: &Message) -> Option<Value> {
        let v = seen(m)?;
        let key = v.to_string();
        let e = self.net.get_mut(&key)?;
        e.1 -= 1;
        if e.1 == 0 {
            self.net.remove(&key);
        }
        Some(v)
    }

    /// `m` was stepped on its receiver (and the receiver persisted); `out` is what it sent.
    /// A test's own input the node refused (an error, such as ProposalDropped) is no step.
    pub fn stepped(
        &mut self,
        m: &Message,
        took: bool,
        out: &[Message],
        peers: &std::collections::HashMap<u64, Interface>,
    ) {
        let t = m.get_msg_type();
        let local = m.term == 0 && (m.from == m.to || m.from == raft::INVALID_ID);
        let (action, args) = match t {
            MessageType::MsgHup => ("State::campaign", json!([node(m.to)])),
            MessageType::MsgBeat => ("State::beat", json!([node(m.to)])),
            MessageType::MsgPropose if local && m.entries.len() == 1 => {
                ("State::propose", json!([node(m.to)]))
            }
            MessageType::MsgTransferLeader if m.term == 0 => {
                ("State::transfer", json!([node(m.to), node(m.from)]))
            }
            _ => match self.take(m) {
                Some(v) => ("State::deliver", json!([v])),
                None => {
                    if self.broken.is_none() {
                        self.broken = Some(format!(
                            "a test stepped a {t:?} the network never carried"
                        ));
                    }
                    return;
                }
            },
        };
        self.sent(out);
        if took || action == "State::deliver" {
            self.line(action, args, peers);
        }
    }

    /// The network's filters lost `m`, which its sender sent.
    pub fn lost(&mut self, m: &Message, peers: &std::collections::HashMap<u64, Interface>) {
        if let Some(v) = self.take(m) {
            self.line("State::drop", json!([v]), peers);
        }
    }

    pub fn write(&mut self) {
        let _ = std::fs::create_dir_all(&self.dir);
        let mut meta = self.meta.clone();
        meta["broken"] = json!(self.broken);
        meta["lines"] = json!(self.lines.len());
        let text: String = self.lines.iter().map(|l| l.to_string() + "\n").collect();
        let _ = std::fs::write(self.dir.join(format!("{}.jsonl", self.name)), text);
        let _ = std::fs::write(self.dir.join(format!("{}.meta.json", self.name)), meta.to_string());
    }
}
