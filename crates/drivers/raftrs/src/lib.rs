//! A driver for three tikv/raft-rs `RawNode`s (`vendor/raft-rs`) against
//! `specs/raftrs/raftrs.spock`'s `wide` (small with check_quorum and an uncommitted-size limit).
//!
//! `generated.rs` is `spock types specs/raftrs/raftrs.spock --model small --lang rust` (a test
//! checks it is current).
//!
//! The driver is the network: it holds every message a node sent and not yet delivered or
//! lost, keyed by what the model sees of it, and delivers the very message the node sent.
//! After each input it handles the node's `Ready`s until there are none: entries and hard
//! state persisted to `MemStorage`, messages into the network, committed entries applied.
//! `tick` is RawNode::tick; the randomized election timeout is fixed (min 3, max 4 ticks).

#[rustfmt::skip]
pub mod generated;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use generated::{
    Applied, Ask, CC, Change, Conf, Data, Disk, DriverError, Ent, Fetch, Fwd, Idle, Kind, Map, Msg,
    Node, Observation, Pend, Policy, PrState, Prog, Pump, RS, Raft, Role, Saved, Snap, SpockOption,
    State,
};
use raft::eraftpb::{
    ConfChangeSingle, ConfChangeTransition, ConfChangeType, ConfChangeV2, ConfState, Entry,
    EntryType, Message, MessageType,
};
use raft::prelude::*;
use raft::protocompat::PbMessage;
use raft::storage::MemStorage;
use raft::{Error, GetEntriesContext, ProgressState, StateRole, Storage};

const NODES: [Node; 3] = [Node::N1, Node::N2, Node::N3];
/// Config::election_tick and min_election_tick (the model's ELECTION).
const ELECTION: usize = 3;

/// Seeded faults in the application's storage handling (the implementation's `Storage`
/// handler, F0014 case study): `$RAFTRS_FAULT` names one of [`FAULTS`], or none.
pub const FAULTS: [&str; 22] = [
    "skip_snapshot",
    "append_drop_last",
    "append_skip_odd",
    "append_twice_stale",
    "append_bump_term",
    "hs_skip",
    "hs_no_vote",
    "hs_term_minus",
    "hs_old_commit",
    "commit_skip",
    "commit_plus",
    "commit_zero",
    "compact_minus",
    "compact_skip",
    "compact_plus",
    "restart_fresh",
    "restart_drop_vote",
    "restart_truncate",
    "restart_commit_zero",
    "restart_term_zero",
    "conf_skip",
    "snapshot_then_old",
];

/// Every entry `store` holds.
fn all_entries(store: &MemStorage) -> Vec<Entry> {
    let (Ok(first), Ok(last)) = (store.first_index(), store.last_index()) else {
        return vec![];
    };
    if last < first {
        return vec![];
    }
    store
        .entries(first, last + 1, None, GetEntriesContext::empty(false))
        .unwrap_or_default()
}

/// One write of a node's MemStorage as a crash may leave it on disk: the hard state and the
/// entries (from index 1: the instance that persists asynchronously never compacts), and what
/// the model sees of them.
#[derive(Clone)]
struct Written {
    hs: HardState,
    ents: Vec<Entry>,
    saved: Saved,
}

fn fault(name: &str) -> bool {
    static FAULT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FAULT.get_or_init(|| std::env::var("RAFTRS_FAULT").unwrap_or_default()) == name
}

/// The model's `PRIO`, as `small` sets it.
fn priority(n: &Node) -> i64 {
    match n {
        Node::N1 | Node::N2 => 2,
        Node::N3 => 1,
    }
}

fn id(n: &Node) -> u64 {
    match n {
        Node::N1 => 1,
        Node::N2 => 2,
        Node::N3 => 3,
    }
}

fn node(id: u64) -> Result<Node, DriverError> {
    match id {
        1 => Ok(Node::N1),
        2 => Ok(Node::N2),
        3 => Ok(Node::N3),
        _ => Err(DriverError::Unmodelled(format!(
            "node {id}, outside the cluster"
        ))),
    }
}

fn opt(id: u64) -> Result<SpockOption<Node>, DriverError> {
    Ok(if id == raft::INVALID_ID {
        SpockOption::None
    } else {
        SpockOption::Some(node(id)?)
    })
}

/// A model instance the driver runs, and the `Config` fields it sets from that instance's
/// constants (`specs/raftrs/raftrs.spock`). Every instance has `wide`'s ticks, check_quorum,
/// uncommitted limit and one entry per MsgAppend; the config matrix (eval/raftrs/WIDTH.md)
/// changes one field each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instance {
    /// `wide` and `wide_restart`: pre-vote, no forwarding, commit broadcast.
    Wide,
    /// `wide_forward`: FORWARD (proposal forwarding on).
    Forward,
    /// `wide_no_pre_vote`: PRE_VOTE false, so check_quorum without pre-vote.
    NoPreVote,
    /// `wide_skip_bcast`: SKIP_BCAST (Config::skip_bcast_commit).
    SkipBcast,
    /// `wide_lease`: READ_LEASE (ReadOnlyOption::LeaseBased).
    Lease,
    /// `wide_conf`: no uncommitted-size or message-size limit (conf changes fit).
    Conf,
    /// `wide_snap`: `wide_conf`'s Config, and the application compacts, requests and
    /// reports snapshots.
    Snap,
    /// `wide_snap_async`: `wide_snap`'s inputs, and the application applies committed
    /// entries and a persisted snapshot only on its `apply_entries` input.
    SnapAsync,
    /// `wide_group`: `wide_conf`'s Config, and the application turns group commit on and
    /// off and assigns commit groups.
    Group,
    /// `wide_inflight`: `wide`'s Config with two MsgAppends in flight per follower; the
    /// application adjusts windows and frees idle buffers.
    Inflight,
    /// `wide_config`: `wide`'s Config, which the application changes at run time
    /// (check_quorum, skip_bcast_commit, priority).
    Config,
    /// `wide_async`: `wide_conf`'s Config; the application applies committed entries only on
    /// its `apply_entries` input.
    Async,
    /// `wide_batch`: `wide`'s Config with batch_append on, which the application turns off
    /// and on.
    Batch,
    /// `wide_fetch`: `wide`'s Config; the application makes MemStorage answer
    /// LogTemporarilyUnavailable and hands fetch contexts back.
    Fetch,
    /// `wide_persist`: `wide`'s Config; the application persists Readys only on its
    /// `persist` input (RawNode::advance_append_async, then on_persist_ready).
    Persist,
    /// `wide_multi`: `wide_conf`'s Config; a leader also takes two-entry proposals.
    Multi,
    /// `wide_defer`: `wide`'s Config; the application may defer a node's Readys (leave
    /// RawNode::ready uncalled) and take them on its `ready` input.
    Defer,
    /// `wide_read`: `wide_restart`'s Config; the application also keeps a ledger of its read
    /// requests (`RaftRs::asks`), which the model's ghost record is checked against.
    Read,
    /// `wide_local`: `wide_conf`'s Config; a leader also steps local MsgReadIndex and
    /// MsgPropose of no entry or two (R-03).
    Local,
    /// `wide_removed`: `wide_conf`'s Config; a node that is no member also campaigns, and a
    /// leader that removed itself is proposed to.
    Removed,
}

impl Instance {
    pub const ALL: [Instance; 20] = [
        Instance::Wide,
        Instance::Forward,
        Instance::NoPreVote,
        Instance::SkipBcast,
        Instance::Lease,
        Instance::Conf,
        Instance::Snap,
        Instance::SnapAsync,
        Instance::Group,
        Instance::Inflight,
        Instance::Config,
        Instance::Async,
        Instance::Batch,
        Instance::Fetch,
        Instance::Persist,
        Instance::Multi,
        Instance::Defer,
        Instance::Read,
        Instance::Local,
        Instance::Removed,
    ];

    /// The model the instance walks (all of them with `restart`).
    pub fn model(self) -> &'static str {
        match self {
            Instance::Wide => "wide_restart",
            Instance::Forward => "wide_forward",
            Instance::NoPreVote => "wide_no_pre_vote",
            Instance::SkipBcast => "wide_skip_bcast",
            Instance::Lease => "wide_lease",
            Instance::Conf => "wide_conf",
            Instance::Snap => "wide_snap",
            Instance::SnapAsync => "wide_snap_async",
            Instance::Group => "wide_group",
            Instance::Inflight => "wide_inflight",
            Instance::Config => "wide_config",
            Instance::Async => "wide_async",
            Instance::Batch => "wide_batch",
            Instance::Fetch => "wide_fetch",
            Instance::Persist => "wide_persist",
            Instance::Multi => "wide_multi",
            Instance::Defer => "wide_defer",
            Instance::Read => "wide_read",
            Instance::Local => "wide_local",
            Instance::Removed => "wide_removed",
        }
    }

    /// The instance whose model is `model`; `wide` (no restart) runs as `Wide`.
    pub fn of_model(model: &str) -> Option<Instance> {
        if model == "wide" {
            return Some(Instance::Wide);
        }
        Instance::ALL.into_iter().find(|i| i.model() == model)
    }

    fn config(self, n: &Node) -> Config {
        let unlimited = matches!(
            self,
            Instance::Conf
                | Instance::Snap
                | Instance::SnapAsync
                | Instance::Group
                | Instance::Async
                | Instance::Multi
                | Instance::Local
                | Instance::Removed
        );
        Config {
            id: id(n),
            election_tick: ELECTION,
            heartbeat_tick: 2,
            // raft-rs draws the randomized timeout from [3, 5); the application pins it with
            // set_randomized_election_timeout after every input (`pin_timeout`), to 3 or to
            // what its last `set_timeout` asked for.
            min_election_tick: ELECTION,
            max_election_tick: ELECTION + 2,
            pre_vote: self != Instance::NoPreVote,
            check_quorum: true,
            // Two one-byte proposals (the model's MAX_UNCOMMITTED).
            max_uncommitted_size: if unlimited { raft::NO_LIMIT } else { 2 },
            priority: priority(n),
            // One entry per MsgAppend (raft-rs wants it at most max_uncommitted_size).
            max_size_per_msg: if unlimited { raft::NO_LIMIT } else { 1 },
            max_inflight_msgs: if self == Instance::Inflight { 2 } else { 256 },
            disable_proposal_forwarding: self != Instance::Forward,
            skip_bcast_commit: self == Instance::SkipBcast,
            batch_append: self == Instance::Batch,
            read_only_option: if self == Instance::Lease {
                raft::ReadOnlyOption::LeaseBased
            } else {
                raft::ReadOnlyOption::Safe
            },
            ..Default::default()
        }
    }
}

fn kind(t: MessageType) -> Result<Kind, DriverError> {
    Ok(match t {
        MessageType::MsgRequestVote => Kind::MsgRequestVote,
        MessageType::MsgRequestVoteResponse => Kind::MsgRequestVoteResponse,
        MessageType::MsgRequestPreVote => Kind::MsgRequestPreVote,
        MessageType::MsgRequestPreVoteResponse => Kind::MsgRequestPreVoteResponse,
        MessageType::MsgAppend => Kind::MsgAppend,
        MessageType::MsgAppendResponse => Kind::MsgAppendResponse,
        MessageType::MsgTimeoutNow => Kind::MsgTimeoutNow,
        MessageType::MsgTransferLeader => Kind::MsgTransferLeader,
        MessageType::MsgHeartbeat => Kind::MsgHeartbeat,
        MessageType::MsgHeartbeatResponse => Kind::MsgHeartbeatResponse,
        MessageType::MsgPropose => Kind::MsgPropose,
        MessageType::MsgReadIndex => Kind::MsgReadIndex,
        MessageType::MsgReadIndexResp => Kind::MsgReadIndexResp,
        MessageType::MsgSnapshot => Kind::MsgSnapshot,
        // The local kinds (MsgHup, MsgBeat, MsgUnreachable, ...) never go on the wire in
        // raft-rs, and the model's `Kind` is what does: a sent one is an output it rules out.
        other => {
            return Err(DriverError::Unmodelled(format!(
                "a node sent {other:?}, which the model has no kind for"
            )));
        }
    })
}

/// What the model sees of a message.
fn seen(m: &Message) -> Result<Msg, DriverError> {
    Ok(Msg {
        kind: kind(m.get_msg_type())?,
        from: node(m.from)?,
        to: node(m.to)?,
        term: m.term as i64,
        log_term: m.log_term as i64,
        index: m.index as i64,
        entries: match m.get_msg_type() {
            // A read's one entry carries its context, which `ctx` holds.
            MessageType::MsgReadIndex | MessageType::MsgReadIndexResp => vec![],
            _ => m.entries.iter().map(ent).collect::<Result<_, _>>()?,
        },
        commit: m.commit as i64,
        commit_term: m.commit_term as i64,
        reject: m.reject,
        reject_hint: m.reject_hint as i64,
        transfer: m.context.as_ref() == b"CampaignTransfer",
        priority: m.priority,
        ctx: match m.get_msg_type() {
            MessageType::MsgReadIndex | MessageType::MsgReadIndexResp => {
                ctx_of(m.entries.first().map_or(&[][..], |e| e.data.as_ref()))?
            }
            MessageType::MsgHeartbeat | MessageType::MsgHeartbeatResponse => {
                ctx_of(m.context.as_ref())?
            }
            _ => 0,
        },
        snap: match m.get_msg_type() {
            MessageType::MsgSnapshot => {
                let md = m.get_snapshot().get_metadata();
                SpockOption::Some(Snap {
                    index: md.index as i64,
                    term: md.term as i64,
                    conf: conf_of(md.get_conf_state())?,
                })
            }
            _ => SpockOption::None,
        },
        request_snapshot: m.request_snapshot as i64,
    })
}

/// What the model sees of a ConfState.
fn conf_of(cs: &ConfState) -> Result<Conf, DriverError> {
    let set = |ids: &[u64]| -> Result<std::collections::BTreeSet<Node>, DriverError> {
        ids.iter().map(|i| node(*i)).collect()
    };
    Ok(Conf {
        voters: set(&cs.voters)?,
        voters_out: set(&cs.voters_outgoing)?,
        learners: set(&cs.learners)?,
        learners_next: set(&cs.learners_next)?,
        auto_leave: cs.auto_leave,
    })
}

/// A log as the model sees it: indices before the dummy index (first - 1) are gone with
/// term 0, the dummy index is gone with its term (-1 for an error), then the entries.
fn log_of(first: u64, dummy: raft::Result<u64>, ents: &[Entry]) -> Result<Vec<Ent>, DriverError> {
    let mut log = vec![];
    for _ in 1..first.saturating_sub(1) {
        log.push(Ent {
            term: 0,
            data: Data::Gone,
        });
    }
    if first >= 2 {
        log.push(Ent {
            term: dummy.map_or(-1, |t| t as i64),
            data: Data::Gone,
        });
    }
    for e in ents {
        log.push(ent(e)?);
    }
    Ok(log)
}

fn role_of(s: StateRole) -> Role {
    match s {
        StateRole::Follower => Role::Follower,
        StateRole::PreCandidate => Role::PreCandidate,
        StateRole::Candidate => Role::Candidate,
        StateRole::Leader => Role::Leader,
    }
}

fn node_id(c: &ConfChangeSingle) -> Result<Node, DriverError> {
    node(c.node_id)
}

/// What the model sees of an entry.
fn ent(e: &Entry) -> Result<Ent, DriverError> {
    let data = match e.get_entry_type() {
        EntryType::EntryNormal => match e.data.as_ref() {
            b"" => Data::Empty,
            b"x" => Data::Prop,
            other => {
                return Err(DriverError::Unmodelled(format!(
                    "an entry with data {other:?}"
                )));
            }
        },
        EntryType::EntryConfChangeV2 => {
            let mut cc = ConfChangeV2::default();
            cc.merge_from_bytes(e.data.as_ref())
                .map_err(|err| DriverError::Unmodelled(err.to_string()))?;
            Data::Conf(Box::new(cc_of(&cc)?))
        }
        EntryType::EntryConfChange => {
            return Err(DriverError::Unmodelled("a ConfChange (v1) entry".into()));
        }
    };
    Ok(Ent {
        term: e.term as i64,
        data,
    })
}

fn change_of(c: &ConfChangeSingle) -> Result<Change, DriverError> {
    let n = node_id(c)?;
    Ok(match c.get_change_type() {
        ConfChangeType::AddNode => Change::AddVoter(n),
        ConfChangeType::AddLearnerNode => Change::AddLearner(n),
        ConfChangeType::RemoveNode => Change::Remove(n),
    })
}

fn cc_of(cc: &ConfChangeV2) -> Result<CC, DriverError> {
    let ch = match cc.changes.as_slice() {
        [] => {
            return match cc.get_transition() {
                ConfChangeTransition::Auto => Ok(CC::Leave),
                t => Err(DriverError::Unmodelled(format!(
                    "an empty conf change with transition {t:?}"
                ))),
            };
        }
        [c] => Box::new(change_of(c)?),
        more => {
            return Err(DriverError::Unmodelled(format!(
                "a conf change of {} changes",
                more.len()
            )));
        }
    };
    Ok(match cc.get_transition() {
        ConfChangeTransition::Auto => CC::Simple(ch),
        ConfChangeTransition::Implicit => CC::Joint { ch, auto: true },
        ConfChangeTransition::Explicit => CC::Joint { ch, auto: false },
    })
}

/// The ConfChangeV2 a `propose_cc` input proposes.
fn cc_v2(c: &CC) -> ConfChangeV2 {
    let single = |ch: &Change| {
        let mut s = ConfChangeSingle::default();
        let (t, n) = match ch {
            Change::AddVoter(n) => (ConfChangeType::AddNode, n),
            Change::AddLearner(n) => (ConfChangeType::AddLearnerNode, n),
            Change::Remove(n) => (ConfChangeType::RemoveNode, n),
        };
        s.set_change_type(t);
        s.node_id = id(n);
        s
    };
    let mut cc = ConfChangeV2::default();
    match c {
        CC::Simple(ch) => cc.changes = vec![single(ch)].into(),
        CC::Joint { ch, auto } => {
            cc.changes = vec![single(ch)].into();
            cc.set_transition(if *auto {
                ConfChangeTransition::Implicit
            } else {
                ConfChangeTransition::Explicit
            });
        }
        CC::Leave => {}
    }
    cc
}

/// A read context as the model's Int: empty is 0, else one byte.
fn ctx_of(data: &[u8]) -> Result<i64, DriverError> {
    match data {
        [] => Ok(0),
        [c] => Ok(*c as i64),
        other => Err(DriverError::Unmodelled(format!(
            "a context the model has no value for: {other:?}"
        ))),
    }
}

fn ctx_bytes(c: i64) -> Vec<u8> {
    if c == 0 { vec![] } else { vec![c as u8] }
}

mod erased {
    /// A value as `observe`'s JSON, for views built from the generated types.
    pub trait Ser {
        fn value(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> Ser for T {
        fn value(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
        }
    }
}

/// A fetch context as the model sees it. raft-rs keeps GetEntriesFor crate-private, so this
/// reads its Debug form, `GetEntriesContext(SendAppend { to: 2, term: 1, aggressively: true })`.
fn fetch_of(c: &GetEntriesContext) -> Result<Fetch, DriverError> {
    let text = format!("{c:?}");
    let field = |name: &str| -> Result<&str, DriverError> {
        let at = text
            .find(&format!("{name}: "))
            .ok_or_else(|| DriverError::Broken(format!("no {name} in {text}")))?;
        let rest = &text[at + name.len() + 2..];
        Ok(rest.split([',', ' ', '}']).next().unwrap_or(""))
    };
    if !text.contains("SendAppend") {
        return Err(DriverError::Broken(format!(
            "a fetch context not for an append: {text}"
        )));
    }
    let num = |name: &str| -> Result<u64, DriverError> {
        field(name)?
            .parse()
            .map_err(|e| DriverError::Broken(format!("{name} in {text}: {e}")))
    };
    Ok(Fetch {
        to: node(num("to")?)?,
        term: num("term")? as i64,
        aggressive: field("aggressively")? == "true",
    })
}

pub struct RaftRs {
    nodes: BTreeMap<Node, RawNode<MemStorage>>,
    /// The network: each message the model sees, and the message a node sent.
    net: BTreeMap<Msg, Message>,
    /// The inputs so far. A `RawNode` can't be copied, so a copy replays them on fresh nodes
    /// (the randomized election timeout has one value, so a run is deterministic).
    history: Vec<generated::Action>,
    /// What each node handed the application to apply, as (index, term), in order. Not part of
    /// the model's state; `internals` (the infection audit) reads it.
    applied: BTreeMap<Node, Vec<(u64, u64)>>,
    /// The instance whose `Config` every node runs.
    instance: Instance,
    /// The read states each node's application got from its `Ready`s, in order.
    reads: BTreeMap<Node, Vec<RS>>,
    /// The read requests each node's application made since it started (`Instance::Read`): the
    /// ledger that read freshness is checked against, kept from raft-rs's state, not the model's.
    asks: BTreeMap<Node, Vec<Ask>>,
    /// What Raft::check_group_commit_consistent answered after each node's last input.
    consistent: BTreeMap<Node, Option<bool>>,
    /// Applying asynchronously: the committed entries each node handed and the application
    /// has not applied yet.
    queued: BTreeMap<Node, Vec<Entry>>,
    /// Persisting asynchronously: the messages of Readys not yet persisted
    /// (Ready::persisted_messages), and the number of the last Ready.
    held: BTreeMap<Node, Vec<Message>>,
    number: BTreeMap<Node, u64>,
    /// Persisting asynchronously, the model's `Disk`: each node's durable cut (MemStorage as
    /// the last on_persist_ready found it) and the writes since, one per input that changed
    /// MemStorage, oldest first. A crash keeps the cut and a prefix of the writes.
    durable: BTreeMap<Node, Written>,
    cache: BTreeMap<Node, Vec<Written>>,
    /// The fetch context the application took from each node's MemStorage after an input
    /// (MemStorage::take_get_entries_context), and whether it set the storage's
    /// trigger_log_unavailable.
    fetch: BTreeMap<Node, GetEntriesContext>,
    unavailable: BTreeMap<Node, bool>,
    /// Whether each node's MemStorage still has trigger_snap_unavailable set (the storage
    /// clears it when a snapshot fails; `pump` checks).
    snap_unavailable: BTreeMap<Node, bool>,
    /// The nodes whose last pump restored a snapshot, with the index `RawNode::snap` reported
    /// for it before the `Ready` that carried it (0: none). Only n's own pump changes n's log
    /// and commit, so the entry stays true until then.
    restored: BTreeMap<Node, u64>,
    /// The nodes whose Readys the application defers (`set_policy`).
    deferring: BTreeMap<Node, bool>,
    /// The randomized election timeout the application pins each node to (`set_timeout`;
    /// the election timeout until then).
    timeout: BTreeMap<Node, usize>,
    /// The `Storage` operations the last input did (F0014 §3), as a trace line's `ops`: the
    /// test target fills it in (`tests/common`), from `saved` before and after the input.
    pub ops: Vec<serde_json::Value>,
    /// Only the aimed test may opt in to calling campaign after removal.
    #[cfg(feature = "test-removed-campaign")]
    pub challenge_guard: bool,
}

impl Clone for RaftRs {
    fn clone(&self) -> Self {
        let mut copy = RaftRs::start(self.instance).expect("start the copy");
        for a in &self.history {
            generated::dispatch(&mut copy, a).expect("replay an input that ran before");
        }
        copy.ops = self.ops.clone();
        copy
    }
}

/// The application applies each committed conf change and persists the ConfState.
fn apply_conf_changes(rn: &mut RawNode<MemStorage>, ents: &[Entry]) -> Result<(), DriverError> {
    for e in ents {
        if e.get_entry_type() == EntryType::EntryConfChangeV2 {
            let mut cc = ConfChangeV2::default();
            cc.merge_from_bytes(e.data.as_ref())
                .map_err(|err| DriverError::Broken(err.to_string()))?;
            // A change the Changer refuses leaves the configuration as it was.
            if let Ok(cs) = rn.apply_conf_change(&cc)
                && !fault("conf_skip")
            {
                rn.mut_store().wl().set_conf_state(cs);
            }
        }
    }
    Ok(())
}

fn applied(r: Result<(), Error>) -> Result<Applied, DriverError> {
    match r {
        Ok(()) => Ok(Applied::Took),
        Err(
            e @ (Error::ProposalDropped
            | Error::StepPeerNotFound
            | Error::StepLocalMsg
            | Error::RequestSnapshotDropped),
        ) => Ok(Applied::Refused(e.to_string())),
        Err(e) => Err(DriverError::Broken(e.to_string())),
    }
}

impl RaftRs {
    /// Three fresh nodes running `instance`'s `Config`.
    pub fn start(instance: Instance) -> Result<Self, DriverError> {
        let mut nodes = BTreeMap::new();
        for n in NODES {
            let store = MemStorage::new_with_conf_state(ConfState::from((vec![1, 2, 3], vec![])));
            nodes.insert(n.clone(), Self::node_on(instance, &n, store)?);
        }
        let mut driver = RaftRs {
            nodes,
            net: BTreeMap::new(),
            history: vec![],
            applied: BTreeMap::new(),
            instance,
            reads: BTreeMap::new(),
            asks: BTreeMap::new(),
            consistent: BTreeMap::new(),
            queued: BTreeMap::new(),
            held: BTreeMap::new(),
            number: BTreeMap::new(),
            durable: BTreeMap::new(),
            cache: BTreeMap::new(),
            fetch: BTreeMap::new(),
            unavailable: BTreeMap::new(),
            snap_unavailable: BTreeMap::new(),
            restored: BTreeMap::new(),
            timeout: BTreeMap::new(),
            deferring: BTreeMap::new(),
            ops: vec![],
            #[cfg(feature = "test-removed-campaign")]
            challenge_guard: false,
        };
        for n in NODES {
            driver.pin_timeout(&n);
            if instance == Instance::Persist {
                let w = driver.written(&n)?;
                driver.durable.insert(n.clone(), w);
            }
        }
        Ok(driver)
    }

    fn node_on(
        instance: Instance,
        n: &Node,
        store: MemStorage,
    ) -> Result<RawNode<MemStorage>, DriverError> {
        let logger = slog::Logger::root(slog::Discard, slog::o!());
        RawNode::new(&instance.config(n), store, &logger)
            .map_err(|e| DriverError::Broken(e.to_string()))
    }

    /// Whether n leads and its progress for `to` is in `state` (when the application would
    /// report on `to`).
    fn waits(&self, n: &Node, to: &Node, state: ProgressState) -> bool {
        let r = &self.nodes[n].raft;
        r.state == StateRole::Leader
            && to != n
            && r.prs().get(id(to)).is_some_and(|pr| pr.state == state)
    }

    /// Sets n's randomized election timeout back to the one the application wants: raft-rs
    /// draws a new one at random whenever a node's term or role changes.
    fn pin_timeout(&mut self, n: &Node) {
        let want = self.timeout.get(n).copied().unwrap_or(ELECTION);
        let r = &mut self.raw(n).raft;
        if r.randomized_election_timeout() != want {
            r.set_randomized_election_timeout(want);
        }
    }

    fn raw(&mut self, n: &Node) -> &mut RawNode<MemStorage> {
        self.nodes.get_mut(n).expect("every node runs")
    }

    /// Handles n's Readys until it has none, as an application persisting synchronously (or,
    /// for `Persist`, writing to MemStorage and leaving on_persist_ready to the `persist`
    /// input), then takes the fetch context the storage recorded, if any.
    fn pump(&mut self, n: &Node) -> Result<(), DriverError> {
        let deferring = self.deferring.get(n).copied().unwrap_or(false);
        self.handle(n, !deferring)
    }

    /// The nodes that are no member in their own configuration (they applied their removal).
    pub fn removed(&self) -> Vec<Node> {
        NODES
            .iter()
            .filter(|n| self.nodes[*n].raft.prs().get(id(n)).is_none())
            .cloned()
            .collect()
    }

    /// Whether the application deferred n's Readys after its last input: the policy `App`
    /// logs (`handle`).
    pub fn defers(&self, n: &Node) -> bool {
        self.deferring.get(n).copied().unwrap_or(false)
    }

    /// The end of an input: with `take`, n's Readys as `pump` describes; without, none
    /// (the application defers them), and only what MemStorage and the timeout need.
    fn handle(&mut self, n: &Node, take: bool) -> Result<(), DriverError> {
        let mut out: Vec<Message> = vec![];
        let mut applied: Vec<(u64, u64)> = vec![];
        // A restored snapshot replaces what the application applied.
        let mut restored = false;
        // What `snap` reported of the pending snapshot before the last `Ready`.
        let mut announced = 0;
        self.restored.remove(n);
        let mut reads: Vec<RS> = vec![];
        let asynchronous = matches!(self.instance, Instance::Async | Instance::SnapAsync);
        let persist_async = self.instance == Instance::Persist;
        let queued = self.queued.entry(n.clone()).or_default();
        let held = self.held.entry(n.clone()).or_default();
        let number = self.number.entry(n.clone()).or_default();
        let rn = self.nodes.get_mut(n).expect("every node runs");
        let apply_ccs = apply_conf_changes;
        // Two consumers of a Ready: the deferring application reads it through the borrowing
        // getters, every other one takes its parts. Both see the same Ready unless raft-rs's
        // accessors disagree, so the model needs no notion of which one ran.
        let borrow = self.instance == Instance::Defer;
        while take && rn.has_ready() {
            announced = rn.snap().map_or(0, |s| s.get_metadata().index);
            let mut rd = rn.ready();
            let states = if borrow {
                rd.read_states().clone()
            } else {
                rd.take_read_states()
            };
            for rs in states {
                reads.push(RS {
                    index: rs.index as i64,
                    ctx: ctx_of(&rs.request_ctx)?,
                });
            }
            if borrow {
                out.extend(rd.messages().iter().cloned());
            } else {
                out.extend(rd.take_messages());
            }
            let committed = if borrow {
                rd.committed_entries().clone()
            } else {
                rd.take_committed_entries()
            };
            if asynchronous {
                queued.extend(committed);
            } else {
                applied.extend(committed.iter().map(|e| (e.index, e.term)));
                apply_ccs(rn, &committed)?;
            }
            let store = rn.mut_store().clone();
            if !rd.snapshot().is_empty() {
                let md = rd.snapshot().get_metadata();
                applied.clear();
                if asynchronous {
                    // The snapshot replaces the state machine, so the committed entries still
                    // queued (all at or before its index: raft-rs ignores an older snapshot)
                    // are not applied. The applied index waits for `apply_entries`.
                    queued.retain(|e| e.index > md.index);
                } else {
                    applied.push((md.index, md.term));
                }
                restored = true;
                let old = all_entries(&store);
                if !fault("skip_snapshot") {
                    store
                        .wl()
                        .apply_snapshot(rd.snapshot().clone())
                        .map_err(|e| DriverError::Broken(e.to_string()))?;
                }
                if fault("snapshot_then_old") {
                    let md = rd.snapshot().get_metadata();
                    let keep: Vec<Entry> = old.into_iter().filter(|e| e.index > md.index).collect();
                    if keep.first().is_some_and(|e| e.index == md.index + 1) {
                        let _ = store.wl().append(&keep);
                    }
                }
            }
            let mut ents: Vec<Entry> = if borrow {
                rd.entries().to_vec()
            } else {
                rd.take_entries()
            };
            if fault("append_drop_last") && ents.len() > 1 {
                ents.pop();
            }
            if fault("append_bump_term")
                && let Some(e) = ents.last_mut()
            {
                e.term += 1;
            }
            let skip = fault("append_skip_odd")
                && ents
                    .first()
                    .is_some_and(|e| e.index % 2 == 1 && e.index > 1);
            if !skip {
                store
                    .wl()
                    .append(&ents)
                    .map_err(|e| DriverError::Broken(e.to_string()))?;
            }
            if fault("append_twice_stale") && !ents.is_empty() {
                // Appends the batch again with the first entry's index one lower when it can:
                // an off-by-one in the application's conflict handling.
                let first = ents[0].index;
                let prev = all_entries(&store)
                    .into_iter()
                    .find(|e| e.index == first - 1);
                if let Some(p) = prev {
                    let mut again = vec![p];
                    again.extend(ents.iter().take(1).cloned());
                    let _ = store.wl().append(&again);
                }
            }
            if let Some(hs) = rd.hs() {
                let mut hs = hs.clone();
                if fault("hs_no_vote") {
                    hs.vote = 0;
                }
                if fault("hs_term_minus") && hs.term > 1 {
                    hs.term -= 1;
                }
                if fault("hs_old_commit") {
                    hs.commit = store.rl().hard_state().commit;
                }
                if !fault("hs_skip") {
                    store.wl().set_hardstate(hs);
                }
            }
            if persist_async {
                // The entries are in MemStorage (raft-rs reads them back), not persisted:
                // what must wait for that waits for the `persist` input.
                if borrow {
                    held.extend(rd.persisted_messages().iter().cloned());
                } else {
                    held.extend(rd.take_persisted_messages());
                }
                *number = rd.number();
                rn.advance_append_async(rd);
                rn.advance_apply();
                continue;
            }
            if borrow {
                out.extend(rd.persisted_messages().iter().cloned());
            } else {
                out.extend(rd.take_persisted_messages());
            }
            let mut light = if asynchronous {
                rn.advance_append(rd)
            } else {
                rn.advance(rd)
            };
            if let Some(c) = light.commit_index() {
                let c = if fault("commit_plus") {
                    c + 1
                } else if fault("commit_zero") {
                    0
                } else {
                    c
                };
                if !fault("commit_skip") {
                    store.wl().mut_hard_state().set_commit(c);
                }
            }
            if borrow {
                out.extend(light.messages().iter().cloned());
            } else {
                out.extend(light.take_messages());
            }
            let committed = if borrow {
                light.committed_entries().clone()
            } else {
                light.take_committed_entries()
            };
            if asynchronous {
                queued.extend(committed);
            } else {
                applied.extend(committed.iter().map(|e| (e.index, e.term)));
                apply_ccs(rn, &committed)?;
                rn.advance_apply();
            }
        }
        if let Some(c) = rn.mut_store().wl().take_get_entries_context() {
            self.fetch.insert(n.clone(), c);
        }
        // Whether a snapshot used the storage's one failure up: asking for one tells (and the
        // trigger is set again if it was still set).
        if self.snap_unavailable.get(n).copied().unwrap_or(false) {
            match rn.store().snapshot(0, 0) {
                Err(Error::Store(raft::StorageError::SnapshotTemporarilyUnavailable)) => {
                    rn.mut_store().wl().trigger_snap_unavailable()
                }
                Ok(_) => {
                    self.snap_unavailable.insert(n.clone(), false);
                }
                Err(e) => return Err(DriverError::Broken(e.to_string())),
            }
        }
        if restored {
            self.applied.insert(n.clone(), vec![]);
            self.restored.insert(n.clone(), announced);
        }
        if persist_async {
            self.write(n)?;
        }
        self.pin_timeout(n);
        let c = self.raw(n).raft.check_group_commit_consistent();
        self.consistent.insert(n.clone(), c);
        self.applied.entry(n.clone()).or_default().extend(applied);
        self.reads.entry(n.clone()).or_default().extend(reads);
        for m in out {
            self.net.insert(seen(&m)?, m);
        }
        Ok(())
    }

    /// The application requests a read with context `c` of `n` (`Instance::Read`): a ledger entry
    /// for each request raft-rs keeps to answer, with the highest commit index of any node now,
    /// and how many read states `n` had. A leader that committed in its term queues it (a context
    /// already queued is dropped), a follower that knows a leader forwards it, any other node
    /// drops it.
    fn ask(&mut self, n: &Node, c: i64) -> Result<(), DriverError> {
        let r = self.observe_node(n)?;
        let committed_in_term = match r.commit {
            0 => false,
            i => r.log.get(i as usize - 1).is_some_and(|e| e.term == r.term),
        };
        let singleton = r.voters.len() == 1 && r.voters_out.is_empty();
        let accepted = match r.role {
            Role::Leader => {
                committed_in_term && (singleton || !r.read_queue.iter().any(|p| p.ctx == c))
            }
            Role::Follower => matches!(r.leader, SpockOption::Some(_)),
            _ => false,
        };
        if accepted {
            let floor = self
                .nodes
                .values()
                .map(|rn| rn.raft.raft_log.committed as i64)
                .max()
                .unwrap_or(0);
            let seen = r.reads.len() as i64;
            self.asks.entry(n.clone()).or_default().push(Ask {
                ctx: c,
                floor,
                seen,
                live: true,
            });
        }
        Ok(())
    }

    /// The network hands `m` to its receiver (RawNode::step).
    fn hand_over(&mut self, m: Msg) -> Result<Applied, DriverError> {
        let Some(raw) = self.net.remove(&m) else {
            return Ok(Applied::Refused("the network holds no such message".into()));
        };
        let to = m.to.clone();
        #[cfg(feature = "test-drop-stale-echo")]
        if raw.get_msg_type() == MessageType::MsgHeartbeatResponse
            && !raw.context.is_empty()
            && self.nodes.values().any(|rn| rn.raft.term > raw.term)
        {
            return Ok(Applied::Took);
        }
        // A forwarded proposal the receiver can't take (no leader, a candidate, a transfer
        // in progress, the uncommitted limit) is dropped: the network delivered it, and the
        // model's step drops it too, so the delivery took.
        // A response from a node with no progress is refused (StepPeerNotFound) the same way:
        // the network delivered it and nothing changed.
        self.input(&to, |rn| match rn.step(raw) {
            Err(Error::ProposalDropped | Error::StepPeerNotFound) => Ok(()),
            r => r,
        })
    }

    /// What n's MemStorage holds, as a write a crash may keep.
    fn written(&self, n: &Node) -> Result<Written, DriverError> {
        let store = self.nodes[n].store();
        let first = store
            .first_index()
            .map_err(|e| DriverError::Broken(e.to_string()))?;
        if first != 1 {
            return Err(DriverError::Unmodelled(format!(
                "a crash of a compacted MemStorage (first index {first})"
            )));
        }
        let hs = store.rl().hard_state().clone();
        Ok(Written {
            hs,
            ents: all_entries(store),
            saved: self.saved(n)?,
        })
    }

    /// The newest write of n that a crash may keep: the last one cached, else the cut.
    fn newest(&self, n: &Node) -> Option<&Written> {
        self.cache
            .get(n)
            .and_then(|c| c.last())
            .or_else(|| self.durable.get(n))
    }

    /// An input's end, persisting asynchronously: what MemStorage holds is cached as one more
    /// write if it changed.
    fn write(&mut self, n: &Node) -> Result<(), DriverError> {
        let w = self.written(n)?;
        if self.newest(n).is_some_and(|last| last.saved == w.saved) {
            return Ok(());
        }
        self.cache.entry(n.clone()).or_default().push(w);
        Ok(())
    }

    /// n's applied index (RaftLog::applied).
    pub fn observe_applied(&self, n: &Node) -> i64 {
        self.nodes[n].raft.raft_log.applied as i64
    }

    /// The write a crash of n keeping k cached writes leaves (`Disk::crash`): the cut for 0,
    /// else the k-th write; none unless k is below the writes cached.
    pub fn cut(&self, n: &Node, k: i64) -> Option<Saved> {
        self.kept(n, k).map(|w| w.saved.clone())
    }

    fn kept(&self, n: &Node, k: i64) -> Option<&Written> {
        let cache = self.cache.get(n).map_or(&[][..], Vec::as_slice);
        let k = usize::try_from(k).ok()?;
        if k >= cache.len() {
            return None;
        }
        if k == 0 {
            self.durable.get(n)
        } else {
            cache.get(k - 1)
        }
    }

    /// n's node restarted on `store`, with what the application applied
    /// (`Config::applied`, from the live node), and its Readys handled.
    fn reboot(&mut self, n: &Node, store: MemStorage) -> Result<(), DriverError> {
        // The application persisted what it applied (with the ConfStates of applied conf
        // changes), so raft-rs hands only what comes after. A snapshot in the storage is applied
        // by then: RaftLog::new starts at the first index minus one, and Config::applied below
        // it is fatal.
        let first = store
            .first_index()
            .map_err(|e| DriverError::Broken(e.to_string()))?;
        let applied = self.nodes[n].raft.raft_log.applied.max(first - 1);
        let mut cfg = self.instance.config(n);
        cfg.applied = applied;
        let logger = slog::Logger::root(slog::Discard, slog::o!());
        let rn =
            RawNode::new(&cfg, store, &logger).map_err(|e| DriverError::Broken(e.to_string()))?;
        self.nodes.insert(n.clone(), rn);
        self.reads.remove(n);
        // The application lost its requests, which stay in the ledger as lost.
        for ask in self.asks.entry(n.clone()).or_default() {
            ask.live = false;
        }
        // Raft-rs hands the unapplied committed entries again. Messages waiting to be persisted
        // and a fetch context were the application's: lost. The storage's trigger stays.
        self.queued.remove(n);
        self.held.remove(n);
        self.number.remove(n);
        self.fetch.remove(n);
        self.pump(n)?;
        Ok(())
    }

    fn input(
        &mut self,
        n: &Node,
        f: impl FnOnce(&mut RawNode<MemStorage>) -> Result<(), Error>,
    ) -> Result<Applied, DriverError> {
        let r = applied(f(self.raw(n)))?;
        self.pump(n)?;
        Ok(r)
    }

    /// Everything the three nodes, their storage, the network and the application hold, for
    /// the infection audit (`harness::audit`): not mapped to the model.
    pub fn internals(&self) -> Result<serde_json::Value, DriverError> {
        let mut nodes = serde_json::Map::new();
        for (n, rn) in &self.nodes {
            let mut m = serde_json::Map::new();
            for (k, v) in rn.raft.audit_fields() {
                m.insert(format!("raft/{}", k.replace('.', "/")), v.into());
            }
            let store = rn.store().rl();
            m.insert(
                "store/hard_state".into(),
                format!("{:?}", store.hard_state()).into(),
            );
            let state = rn
                .store()
                .initial_state()
                .map_err(|e| DriverError::Broken(e.to_string()))?;
            m.insert(
                "store/conf_state".into(),
                format!("{:?}", state.conf_state).into(),
            );
            drop(store);
            let first = rn
                .store()
                .first_index()
                .map_err(|e| DriverError::Broken(e.to_string()))?;
            let last = rn
                .store()
                .last_index()
                .map_err(|e| DriverError::Broken(e.to_string()))?;
            let ents = if last < first {
                vec![]
            } else {
                rn.store()
                    .entries(first, last + 1, None, raft::GetEntriesContext::empty(false))
                    .map_err(|e| DriverError::Broken(e.to_string()))?
            };
            m.insert(
                "store/entries".into(),
                ents.iter()
                    .map(|e| format!("{}:{}:{:?}", e.index, e.term, e.get_entry_type()))
                    .collect::<Vec<_>>()
                    .into(),
            );
            let app = self.applied.get(n).cloned().unwrap_or_default();
            m.insert(
                "app/applied".into(),
                app.iter()
                    .map(|(i, t)| format!("{i}:{t}"))
                    .collect::<Vec<_>>()
                    .into(),
            );
            nodes.insert(format!("{n:?}"), serde_json::Value::Object(m));
        }
        let net: Vec<String> = self.net.values().map(|m| format!("{m:?}")).collect();
        Ok(serde_json::json!({ "nodes": nodes, "wire": net }))
    }

    /// What n's MemStorage holds: the hard state and the entries (the model's `Storage`
    /// handler, F0014; a restart reads it back).
    pub fn saved(&self, n: &Node) -> Result<Saved, DriverError> {
        let store = self.nodes[n].store();
        let hs = store.rl().hard_state().clone();
        let broken = |e: Error| DriverError::Broken(e.to_string());
        let first = store.first_index().map_err(broken)?;
        let last = store.last_index().map_err(broken)?;
        let raw = if last < first {
            vec![]
        } else {
            store
                .entries(first, last + 1, None, GetEntriesContext::empty(false))
                .map_err(broken)?
        };
        Ok(Saved {
            term: hs.term as i64,
            vote: opt(hs.vote)?,
            commit: hs.commit as i64,
            log: log_of(first, store.term(first - 1), &raw)?,
        })
    }

    /// Other copies of model fields raft-rs keeps (`harness::views`), each of which must
    /// agree with `observe` once a step's `Ready`s are handled:
    ///
    /// - `storage`: term, vote, commit and log as persisted to `MemStorage` (what a restart
    ///   would read back);
    /// - `applied`: the commit index as `raft_log.applied` and as the entries the application
    ///   was handed, which must be the log's first `commit` entries.
    ///
    /// As (view, [(path, value)]) with `observe`'s paths (`node.n1.term`).
    pub fn views(&self) -> Result<Vec<(String, Vec<(String, serde_json::Value)>)>, DriverError> {
        let json = |v: &dyn erased::Ser| v.value();
        let mut storage = vec![];
        let mut applied = vec![];
        for (n, rn) in &self.nodes {
            let name = json(n)
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{n:?}"));
            let at = |f: &str| format!("node.{name}.{f}");
            // MemStorage lags raft-rs's memory while the application defers n's Readys.
            let hs = rn.store().rl().hard_state().clone();
            if !self.defers(n) {
                storage.push((at("term"), serde_json::json!(hs.term as i64)));
                storage.push((at("vote"), json(&opt(hs.vote)?)));
                storage.push((at("commit"), serde_json::json!(hs.commit as i64)));
                let first = rn
                    .store()
                    .first_index()
                    .map_err(|e| DriverError::Broken(e.to_string()))?;
                let last = rn
                    .store()
                    .last_index()
                    .map_err(|e| DriverError::Broken(e.to_string()))?;
                let raw = if last < first {
                    vec![]
                } else {
                    rn.store()
                        .entries(first, last + 1, None, raft::GetEntriesContext::empty(false))
                        .map_err(|e| DriverError::Broken(e.to_string()))?
                };
                let ents = log_of(first, rn.store().term(first - 1), &raw)?;
                storage.push((at("log"), json(&ents)));
            }
            let handed = self.applied.get(n).cloned().unwrap_or_default();
            applied.push((
                at("applied"),
                serde_json::json!(handed.last().map_or(0, |(i, _)| *i as i64)),
            ));
            // The entries still in the log (compaction drops the rest).
            let first = rn.raft.raft_log.first_index();
            for (i, t) in handed.iter().filter(|(i, _)| *i >= first) {
                applied.push((
                    format!("{}[{}].term", at("log"), i.saturating_sub(1)),
                    serde_json::json!(*t as i64),
                ));
            }
        }
        // A leader's own progress: what it has persisted of its log.
        let mut progress = vec![];
        for (n, rn) in &self.nodes {
            let r = &rn.raft;
            if r.state != StateRole::Leader {
                continue;
            }
            let name = json(n)
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{n:?}"));
            // A leader that removed itself keeps no progress of its own.
            let Some(own) = r.prs().get(id(n)) else {
                continue;
            };
            progress.push((
                format!("node.{name}.persisted"),
                serde_json::json!(own.matched),
            ));
        }
        // The wire: what `seen` drops of each message must be what its model fields imply.
        // A vote request's `deprecated_priority` repeats a positive priority; `context` is
        // empty or `CampaignTransfer`, which is `transfer`. `net` is in `self.net`'s order.
        let mut wire = vec![];
        for (i, m) in self.net.values().enumerate() {
            let vote = matches!(
                m.get_msg_type(),
                MessageType::MsgRequestVote | MessageType::MsgRequestPreVote
            );
            let priority = if vote && m.priority > 0 {
                m.deprecated_priority as i64
            } else {
                m.priority
            };
            wire.push((format!("net[{i}].priority"), serde_json::json!(priority)));
            // A heartbeat's context is a read's (`ctx`), never CampaignTransfer.
            let beat = matches!(
                m.get_msg_type(),
                MessageType::MsgHeartbeat | MessageType::MsgHeartbeatResponse
            );
            let transfer = match m.context.as_ref() {
                _ if beat => serde_json::json!(false),
                b"" => serde_json::json!(false),
                b"CampaignTransfer" => serde_json::json!(true),
                other => serde_json::json!(format!("context {}", String::from_utf8_lossy(other))),
            };
            wire.push((format!("net[{i}].transfer"), transfer));
        }
        // The getters an application polls between Readys. `soft_state` is a second copy of
        // role and leader. Every read state is either handed (`reads`) or still in raft-rs
        // (`ready_read_count`). Right after a restore, the commit is the snapshot's index,
        // which `snap` reported before the Ready carried the snapshot.
        let mut getters = vec![];
        for (n, rn) in &self.nodes {
            let r = &rn.raft;
            let name = json(n)
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{n:?}"));
            let at = |f: &str| format!("node.{name}.{f}");
            let ss = r.soft_state();
            getters.push((at("role"), json(&role_of(ss.raft_state))));
            getters.push((at("leader"), json(&opt(ss.leader_id)?)));
            // The handed reads, then as many of the read states raft-rs still holds as
            // ready_read_count says (an empty array has no `.len` path to compare, so the
            // whole array is the field).
            let mut reads: Vec<serde_json::Value> = self
                .reads
                .get(n)
                .map_or(vec![], |rs| rs.iter().map(|x| json(x)).collect());
            for rs in r.read_states.iter().take(r.ready_read_count()) {
                reads.push(json(&RS {
                    index: rs.index as i64,
                    ctx: ctx_of(&rs.request_ctx)?,
                }));
            }
            getters.push((at("reads"), serde_json::Value::Array(reads)));
            if let Some(index) = self.restored.get(n) {
                getters.push((at("commit"), serde_json::json!(*index as i64)));
            }
        }
        Ok(vec![
            ("storage".into(), storage),
            ("applied".into(), applied),
            ("progress".into(), progress),
            ("wire".into(), wire),
            ("getters".into(), getters),
        ])
    }

    fn observe_node(&self, n: &Node) -> Result<Raft, DriverError> {
        let r = &self.nodes[n].raft;
        let saved = self.saved(n)?;
        let last = r.raft_log.last_index();
        let first = r.raft_log.first_index();
        let raw = if last < first {
            vec![]
        } else {
            r.raft_log
                .slice(first, last + 1, None, GetEntriesContext::empty(false))
                .map_err(|e| DriverError::Broken(e.to_string()))?
        };
        let log = log_of(first, r.raft_log.term(first - 1), &raw)?;
        let cs = r.prs().conf().to_conf_state();
        let set = |ids: &[u64]| -> Result<std::collections::BTreeSet<Node>, DriverError> {
            ids.iter().map(|i| node(*i)).collect()
        };
        let voters = set(&cs.voters)?;
        let voters_out = set(&cs.voters_outgoing)?;
        let learners = set(&cs.learners)?;
        let learners_next = set(&cs.learners_next)?;
        let role = role_of(r.state);
        let votes = r
            .prs()
            .votes()
            .iter()
            .map(|(v, g)| Ok((node(*v)?, *g)))
            .collect::<Result<Map<_, _>, DriverError>>()?;
        let mut prs = Map(BTreeMap::new());
        if r.state == StateRole::Leader {
            for p in NODES.iter().filter(|p| *p != n) {
                let Some(pr) = r.prs().get(id(p)) else {
                    continue;
                };
                let (ins, start, cap, incoming, buf) = pr.ins.testbed_view();
                let state = match pr.state {
                    ProgressState::Probe => PrState::Probe,
                    ProgressState::Replicate => PrState::Replicate,
                    ProgressState::Snapshot => PrState::Snapshot,
                };
                prs.0.insert(
                    p.clone(),
                    Prog {
                        matched: pr.matched as i64,
                        next_idx: pr.next_idx as i64,
                        state,
                        paused: pr.paused,
                        recent_active: pr.recent_active,
                        pending_snapshot: pr.pending_snapshot as i64,
                        pending_req: pr.pending_request_snapshot as i64,
                        ins: ins.into_iter().map(|i| i as i64).collect(),
                        ins_start: start as i64,
                        cap: cap as i64,
                        incoming: incoming.map_or(-1, |c| c as i64),
                        buf: buf as i64,
                    },
                );
            }
        }
        Ok(Raft {
            term: r.term as i64,
            vote: opt(r.vote)?,
            role,
            leader: opt(r.leader_id)?,
            lead_transferee: match r.lead_transferee {
                None => SpockOption::None,
                Some(t) => SpockOption::Some(node(t)?),
            },
            log,
            commit: r.raft_log.committed as i64,
            votes,
            prs,
            election_elapsed: r.election_elapsed as i64,
            heartbeat_elapsed: r.heartbeat_elapsed() as i64,
            uncommitted: r.uncommitted_size() as i64,
            // The read states the application was handed, then those raft-rs still holds.
            reads: {
                let mut reads = self.reads.get(n).cloned().unwrap_or_default();
                for rs in &r.read_states {
                    reads.push(RS {
                        index: rs.index as i64,
                        ctx: ctx_of(&rs.request_ctx)?,
                    });
                }
                reads
            },
            handed: self.reads.get(n).map_or(0, Vec::len) as i64,
            read_count: Some(r.ready_read_count() as i64),
            outbox: r.msgs.iter().map(seen).collect::<Result<_, _>>()?,
            read_queue: r
                .read_only
                .read_index_queue
                .iter()
                .map(|c| {
                    let st = r.read_only.pending_read_index.get(c).ok_or_else(|| {
                        DriverError::Broken("a queued read context has no status".into())
                    })?;
                    let mut acks = st
                        .acks
                        .iter()
                        .map(|a| node(*a))
                        .collect::<Result<Vec<_>, _>>()?;
                    acks.sort();
                    Ok(Pend {
                        from: opt(st.req.from)?,
                        ctx: ctx_of(c)?,
                        index: st.index as i64,
                        acks: acks.into_iter().collect(),
                    })
                })
                .collect::<Result<Vec<_>, DriverError>>()?,
            postponed: r
                .pending_read_index_messages
                .messages()
                .iter()
                .map(|m| {
                    Ok(Fwd {
                        from: node(m.from)?,
                        ctx: ctx_of(m.entries.first().map_or(&[][..], |e| e.data.as_ref()))?,
                    })
                })
                .collect::<Result<Vec<_>, DriverError>>()?,
            pending_count: Some(r.pending_read_count() as i64),
            voters,
            voters_out,
            learners,
            learners_next,
            auto_leave: cs.auto_leave,
            pending_conf: r.pending_conf_index as i64,
            promotable: r.promotable(),
            applied: r.raft_log.applied as i64,
            pending_req: r.pending_request_snapshot as i64,
            group_commit: r.group_commit(),
            // Every member's commit group, as this node's tracker holds it.
            groups: Map(r
                .prs()
                .iter()
                .map(|(p, pr)| Ok((node(*p)?, pr.commit_group_id as i64)))
                .collect::<Result<BTreeMap<_, _>, DriverError>>()?),
            // The progresses `prs` leaves out: all of them off the lead, the leader's own.
            idle: Map(r
                .prs()
                .iter()
                .filter(|(p, _)| r.state != StateRole::Leader || **p == id(n))
                .map(|(p, pr)| {
                    let (_, _, cap, _, buf) = pr.ins.testbed_view();
                    Ok((
                        node(*p)?,
                        Idle {
                            cap: cap as i64,
                            buf: buf as i64,
                        },
                    ))
                })
                .collect::<Result<BTreeMap<_, _>, DriverError>>()?),
            inflight_bytes: Some(r.inflight_buffers_size() as i64),
            check_quorum: r.check_quorum,
            skip_bcast: r
                .audit_fields()
                .iter()
                .any(|(k, v)| k == "skip_bcast_commit" && v == "true"),
            priority: r.priority,
            in_lease: Some(r.in_lease()),
            election_timeout: r.election_timeout() as i64,
            heartbeat_timeout: r.heartbeat_timeout() as i64,
            rand_timeout: r.randomized_election_timeout() as i64,
            gc_consistent: match self.consistent.get(n).copied().flatten() {
                None => SpockOption::None,
                Some(c) => SpockOption::Some(c),
            },
            batch_append: r
                .audit_fields()
                .iter()
                .any(|(k, v)| k == "batch_append" && v == "true"),
            persisted: r.raft_log.persisted as i64,
            apply_limit: r.raft_log.max_apply_unpersisted_log_limit as i64,
            stable: r.raft_log.unstable.offset as i64 - 1,
            held: self
                .held
                .get(n)
                .map_or(Ok(Default::default()), |ms| ms.iter().map(seen).collect())?,
            log_unavailable: self.unavailable.get(n).copied().unwrap_or(false),
            snap_unavailable: self.snap_unavailable.get(n).copied().unwrap_or(false),
            own: match r.prs().get(id(n)) {
                Some(pr) if self.instance == Instance::Persist => {
                    SpockOption::Some(pr.matched as i64)
                }
                _ => SpockOption::None,
            },
            fetch: match self.fetch.get(n) {
                None => SpockOption::None,
                Some(c) => SpockOption::Some(fetch_of(c)?),
            },
            stored: self.nodes[n].store().rl().hard_state().commit as i64,
            saved_term: saved.term,
            saved_vote: saved.vote,
            saved_log: saved.log,
            stored_conf: conf_of(
                &self.nodes[n]
                    .store()
                    .initial_state()
                    .map_err(|e| DriverError::Broken(e.to_string()))?
                    .conf_state,
            )?,
        })
    }
}

/// The `Raft` methods [`RaftRs::internal`] calls to read private fields. A mutant of one of
/// these changes the dump itself, not only the node.
pub const INTERNAL_ACCESSORS: &[&str] = &[
    "Raft<T>::prs",
    "Raft<T>::heartbeat_elapsed",
    "Raft<T>::election_timeout",
    "Raft<T>::heartbeat_timeout",
    "Raft<T>::promotable",
    "Raft<T>::uncommitted_size",
];

impl RaftRs {
    /// Everything this driver can read of the three nodes and the network, far beyond what
    /// [`generated::Driver::observe`] shows the model: each field rendered as text, keyed by
    /// `node.field`. For telling a mutant that never changes state from one that changes
    /// state the observation leaves out (eval/raftrs/infection.py). Reads public fields and
    /// the accessors in [`INTERNAL_ACCESSORS`], never raft.rs's derived getters such as
    /// `hard_state()`. Leaves out `randomized_election_timeout`, which raft-rs draws at random
    /// (the driver never ticks, so it decides nothing here).
    pub fn internal(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (n, rn) in &self.nodes {
            let r = &rn.raft;
            let l = &r.raft_log;
            let store = rn.store();
            let first = store.first_index().unwrap_or(0);
            let last = store.last_index().unwrap_or(0);
            let fields: Vec<(&str, String)> = vec![
                ("term", r.term.to_string()),
                ("vote", r.vote.to_string()),
                ("state", format!("{:?}", r.state)),
                ("leader_id", r.leader_id.to_string()),
                ("lead_transferee", format!("{:?}", r.lead_transferee)),
                ("pending_conf_index", r.pending_conf_index.to_string()),
                (
                    "pending_request_snapshot",
                    r.pending_request_snapshot.to_string(),
                ),
                ("read_states", format!("{:?}", r.read_states)),
                ("read_only", format!("{:?}", r.read_only)),
                (
                    "pending_read_index_messages",
                    format!("{:?}", r.pending_read_index_messages),
                ),
                ("election_elapsed", r.election_elapsed.to_string()),
                ("max_inflight", r.max_inflight.to_string()),
                ("max_msg_size", r.max_msg_size.to_string()),
                ("check_quorum", r.check_quorum.to_string()),
                ("pre_vote", r.pre_vote.to_string()),
                ("priority", r.priority.to_string()),
                ("msgs", format!("{:?}", r.msgs)),
                ("heartbeat_elapsed", r.heartbeat_elapsed().to_string()),
                ("election_timeout", r.election_timeout().to_string()),
                ("heartbeat_timeout", r.heartbeat_timeout().to_string()),
                ("promotable", r.promotable().to_string()),
                ("uncommitted_size", r.uncommitted_size().to_string()),
                ("log.committed", l.committed.to_string()),
                ("log.applied", l.applied.to_string()),
                ("log.persisted", l.persisted.to_string()),
                ("log.unstable", format!("{:?}", l.unstable())),
                ("prs.conf", format!("{:?}", r.prs().conf())),
                (
                    "prs.votes",
                    format!("{:?}", r.prs().votes().iter().collect::<BTreeMap<_, _>>()),
                ),
                (
                    "prs.progress",
                    format!("{:?}", r.prs().iter().collect::<BTreeMap<_, _>>()),
                ),
                ("store.state", format!("{:?}", store.initial_state())),
                (
                    "store.entries",
                    if last < first {
                        "[]".to_string()
                    } else {
                        format!(
                            "{:?}",
                            store.entries(first, last + 1, None, GetEntriesContext::empty(false))
                        )
                    },
                ),
            ];
            for (k, v) in fields {
                out.insert(format!("{n:?}.{k}"), v);
            }
        }
        out.insert(
            "net".into(),
            format!("{:?}", self.net.values().collect::<Vec<_>>()),
        );
        out
    }
}

impl generated::Driver for RaftRs {
    fn init(_: &State) -> Result<Self, DriverError> {
        RaftRs::start(Instance::Wide)
    }

    /// A new RawNode on n's MemStorage as a process restart reads it back with every write on
    /// disk (`crash` keeps fewer), with `Config::applied` from the live node: the application
    /// keeps what it applied.
    fn restart(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Restart { n: n.clone() });
        let mut store = self.nodes[&n].store().clone();
        if fault("restart_fresh") {
            store = MemStorage::new_with_conf_state(ConfState::from((vec![1, 2, 3], vec![])));
        }
        if fault("restart_drop_vote") {
            store.wl().mut_hard_state().vote = 0;
        }
        if fault("restart_commit_zero") {
            store.wl().mut_hard_state().commit = 0;
        }
        if fault("restart_term_zero") {
            store.wl().mut_hard_state().term = 0;
        }
        if fault("restart_truncate") {
            // Loses the last entry: appending the one before it alone truncates after it.
            let ents = all_entries(&store);
            if ents.len() >= 2 {
                let _ = store.wl().append(&ents[ents.len() - 2..ents.len() - 1]);
            }
        }
        // Every write reached the disk, which is now the durable cut (`Disk::load`).
        if self.instance == Instance::Persist {
            let w = self.written(&n)?;
            self.durable.insert(n.clone(), w);
            self.cache.remove(&n);
        }
        self.reboot(&n, store)?;
        Ok(Applied::Took)
    }

    /// n crashes with its durable cut and the first k writes after it on disk, and restarts
    /// on a MemStorage rebuilt from them. The ConfState is the live one: it is what the
    /// application applied, which it keeps with the applied index.
    fn crash(&mut self, n: Node, k: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Crash { n: n.clone(), k });
        let Some(kept) = self.kept(&n, k).cloned() else {
            return Ok(Applied::Refused(format!(
                "no crash keeps {k} of the writes cached"
            )));
        };
        let cs = self.nodes[&n]
            .store()
            .initial_state()
            .map_err(|e| DriverError::Broken(e.to_string()))?
            .conf_state;
        let store = MemStorage::new_with_conf_state(cs);
        store
            .wl()
            .append(&kept.ents)
            .map_err(|e| DriverError::Broken(e.to_string()))?;
        store.wl().set_hardstate(kept.hs.clone());
        self.durable.insert(n.clone(), kept);
        self.cache.remove(&n);
        self.reboot(&n, store)?;
        Ok(Applied::Took)
    }

    /// Restarts n from its MemStorage with the hard state's commit one past the last entry:
    /// clean raft-rs panics in Raft::load_state, which is the refusal the model expects. The
    /// running node and its storage stay as they were.
    fn restart_corrupt(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::RestartCorrupt { n: n.clone() });
        let store = self.nodes[&n].store().clone();
        let hs = store.rl().hard_state().clone();
        let last = store
            .last_index()
            .map_err(|e| DriverError::Broken(e.to_string()))?;
        store.wl().mut_hard_state().commit = last + 1;
        let mut cfg = self.instance.config(&n);
        cfg.applied = self.nodes[&n].raft.raft_log.applied;
        let logger = slog::Logger::root(slog::Discard, slog::o!());
        let started = catch_unwind(AssertUnwindSafe(|| {
            RawNode::new(&cfg, store.clone(), &logger).is_ok()
        }));
        store.wl().set_hardstate(hs);
        Ok(match started {
            Ok(true) => Applied::Took,
            Ok(false) => Applied::Refused("RawNode::new failed on corrupt storage".into()),
            Err(_) => Applied::Refused("Raft::load_state refused corrupt storage".into()),
        })
    }

    /// RawNode::campaign by a node that is no member, which the application asks for as it is:
    /// raft-rs's hup has no promotable check, and a win panics in become_leader (R-07).
    fn campaign_removed(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::CampaignRemoved { n: n.clone() });
        let r = &self.nodes[&n].raft;
        if r.state == StateRole::Leader || r.prs().get(id(&n)).is_some() {
            return Ok(Applied::Refused(
                "a member or a leader: `campaign` is its input".into(),
            ));
        }
        self.input(&n, |rn| rn.campaign())
    }

    /// RawNode::propose to a leader that removed itself. raft-rs drops it (ProposalDropped),
    /// which is the model's nothing changed, so the driver reports it taken; a leader that
    /// appended it instead would differ from the model in its log.
    fn propose_removed(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::ProposeRemoved { n: n.clone() });
        let r = &self.nodes[&n].raft;
        if r.state != StateRole::Leader || r.prs().get(id(&n)).is_some() {
            return Ok(Applied::Refused(
                "not a leader that removed itself: `propose` is its input".into(),
            ));
        }
        self.input(&n, |rn| match rn.propose(vec![], b"x".to_vec()) {
            Err(Error::ProposalDropped) => Ok(()),
            r => r,
        })
    }

    fn campaign(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Campaign { n: n.clone() });
        // raft-rs lets a node that is no member campaign (hup has no promotable check), and one
        // that wins panics in become_leader; the model keeps it from campaigning, so the
        // application does not ask (a restarted node that removed itself reaches this).
        let r = &self.nodes[&n].raft;
        if r.state != StateRole::Leader && r.prs().get(id(&n)).is_none() {
            #[cfg(feature = "test-removed-campaign")]
            if self.challenge_guard {
                return self.input(&n, |rn| rn.campaign());
            }
            return Ok(Applied::Refused(
                "no member: the model keeps it from campaigning".into(),
            ));
        }
        self.input(&n, |rn| rn.campaign())
    }

    fn beat(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::Beat { n: n.clone() });
        self.input(&n, |rn| {
            rn.ping();
            Ok(())
        })
    }

    fn tick(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::Tick { n: n.clone() });
        self.input(&n, |rn| {
            rn.tick();
            Ok(())
        })
    }

    fn propose(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Propose { n: n.clone() });
        self.input(&n, |rn| rn.propose(vec![], b"x".to_vec()))
    }

    fn transfer(&mut self, n: Node, to: Node) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::Transfer {
            n: n.clone(),
            to: to.clone(),
        });
        self.input(&n, |rn| {
            rn.transfer_leader(id(&to));
            Ok(())
        })
    }

    fn read(&mut self, n: Node, c: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Read { n: n.clone(), c });
        if self.instance == Instance::Read {
            self.ask(&n, c)?;
        }
        self.input(&n, |rn| {
            rn.read_index(ctx_bytes(c));
            Ok(())
        })
    }

    fn propose_cc(&mut self, n: Node, c: CC) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::ProposeCc {
            n: n.clone(),
            c: c.clone(),
        });
        // raft-rs sets pending_conf_index before append_entry refuses a conf change for its
        // size, so a ProposalDropped that changed it took.
        self.input(&n, |rn| {
            let before = rn.raft.pending_conf_index;
            match rn.propose_conf_change(vec![], cc_v2(&c)) {
                Err(Error::ProposalDropped) if rn.raft.pending_conf_index != before => Ok(()),
                r => r,
            }
        })
    }

    /// MemStorage::compact up to the applied index (the commit index, unless the application
    /// applies on its own input).
    fn compact(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Compact { n: n.clone() });
        let rn = self.raw(&n);
        let applied = rn.raft.raft_log.applied;
        if applied <= rn.raft.raft_log.first_index() {
            return Ok(Applied::Refused("nothing applied to compact".into()));
        }
        let store = rn.mut_store().clone();
        let to = if fault("compact_minus") {
            applied - 1
        } else if fault("compact_plus") {
            (applied + 1).min(store.last_index().unwrap_or(applied))
        } else {
            applied
        };
        if !fault("compact_skip") {
            store
                .wl()
                .compact(to)
                .map_err(|e| DriverError::Broken(e.to_string()))?;
        }
        self.pump(&n)?;
        Ok(Applied::Took)
    }

    fn request_snapshot(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::RequestSnapshot { n: n.clone() });
        self.input(&n, |rn| rn.request_snapshot())
    }

    /// RawNode::report_snapshot, which the application calls only for a snapshot it sent.
    fn report_snapshot(&mut self, n: Node, to: Node, ok: bool) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::ReportSnapshot {
            n: n.clone(),
            to: to.clone(),
            ok,
        });
        if !self.waits(&n, &to, ProgressState::Snapshot) {
            return Ok(Applied::Refused("no snapshot in flight to report".into()));
        }
        self.input(&n, |rn| {
            rn.report_snapshot(
                id(&to),
                if ok {
                    raft::SnapshotStatus::Finish
                } else {
                    raft::SnapshotStatus::Failure
                },
            );
            Ok(())
        })
    }

    /// RawNode::report_unreachable, for a follower the leader replicates to.
    fn report_unreachable(&mut self, n: Node, to: Node) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::ReportUnreachable {
            n: n.clone(),
            to: to.clone(),
        });
        if !self.waits(&n, &to, ProgressState::Replicate) {
            return Ok(Applied::Refused("not replicating to it".into()));
        }
        self.input(&n, |rn| {
            rn.report_unreachable(id(&to));
            Ok(())
        })
    }

    fn enable_group_commit(&mut self, n: Node, on: bool) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::EnableGroupCommit { n: n.clone(), on });
        self.input(&n, |rn| {
            rn.raft.enable_group_commit(on);
            Ok(())
        })
    }

    /// Raft::assign_commit_groups for one member, to group 1 or 2.
    fn assign_group(&mut self, n: Node, p: Node, g: i64) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::AssignGroup {
            n: n.clone(),
            p: p.clone(),
            g,
        });
        if !(1..=2).contains(&g) || self.nodes[&n].raft.prs().get(id(&p)).is_none() {
            return Ok(Applied::Refused("no such member or group".into()));
        }
        self.input(&n, |rn| {
            rn.raft.assign_commit_groups(&[(id(&p), g as u64)]);
            Ok(())
        })
    }

    fn clear_groups(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::ClearGroups { n: n.clone() });
        self.input(&n, |rn| {
            rn.raft.clear_commit_group();
            Ok(())
        })
    }

    /// Raft::adjust_max_inflight_msgs for a member, to a cap of 0 to 3.
    fn adjust_inflight(&mut self, n: Node, to: Node, c: i64) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::AdjustInflight {
            n: n.clone(),
            to: to.clone(),
            c,
        });
        if !(0..=3).contains(&c) || self.nodes[&n].raft.prs().get(id(&to)).is_none() {
            return Ok(Applied::Refused("no such member or cap".into()));
        }
        self.input(&n, |rn| {
            rn.raft.adjust_max_inflight_msgs(id(&to), c as usize);
            Ok(())
        })
    }

    fn free_buffers(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::FreeBuffers { n: n.clone() });
        self.input(&n, |rn| {
            rn.raft.maybe_free_inflight_buffers();
            Ok(())
        })
    }

    fn set_check_quorum(&mut self, n: Node, b: bool) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetCheckQuorum { n: n.clone(), b });
        self.input(&n, |rn| {
            rn.raft.set_check_quorum(b);
            Ok(())
        })
    }

    fn set_skip_bcast(&mut self, n: Node, b: bool) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetSkipBcast { n: n.clone(), b });
        self.input(&n, |rn| {
            rn.raft.skip_bcast_commit(b);
            Ok(())
        })
    }

    fn set_priority(&mut self, n: Node, p: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetPriority { n: n.clone(), p });
        if !(-1..=2).contains(&p) {
            return Ok(Applied::Refused("no such priority".into()));
        }
        self.input(&n, |rn| {
            rn.set_priority(p);
            Ok(())
        })
    }

    fn set_policy(&mut self, n: Node, p: Policy) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::SetPolicy {
            n: n.clone(),
            p: p.clone(),
        });
        if self.instance != Instance::Defer {
            return Ok(Applied::Refused(
                "Readys are handled after every input".into(),
            ));
        }
        self.deferring.insert(n.clone(), p == Policy::Defer);
        self.input(&n, |_| Ok(()))
    }

    fn ready(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::Ready { n: n.clone() });
        if self.instance != Instance::Defer {
            return Ok(Applied::Refused(
                "Readys are handled after every input".into(),
            ));
        }
        self.handle(&n, true)?;
        Ok(Applied::Took)
    }

    fn set_apply_limit(&mut self, n: Node, l: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetApplyLimit { n: n.clone(), l });
        if self.instance != Instance::Persist {
            return Ok(Applied::Refused("Readys are persisted at once".into()));
        }
        let Some(l) = u64::try_from(l).ok().filter(|l| *l <= 2) else {
            return Ok(Applied::Refused("no such limit".into()));
        };
        self.input(&n, |rn| {
            rn.raft.set_max_apply_unpersisted_log_limit(l);
            Ok(())
        })
    }

    fn set_timeout(&mut self, n: Node, t: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetTimeout { n: n.clone(), t });
        let Some(t) = usize::try_from(t)
            .ok()
            .filter(|t| (ELECTION..ELECTION + 2).contains(t))
        else {
            return Ok(Applied::Refused("no such timeout".into()));
        };
        self.timeout.insert(n.clone(), t);
        self.input(&n, |_| Ok(()))
    }

    fn set_batch_append(&mut self, n: Node, b: bool) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetBatchAppend { n: n.clone(), b });
        self.input(&n, |rn| {
            rn.set_batch_append(b);
            Ok(())
        })
    }

    fn set_unavailable(&mut self, n: Node, b: bool) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SetUnavailable { n: n.clone(), b });
        self.unavailable.insert(n.clone(), b);
        self.input(&n, |rn| {
            rn.mut_store().wl().trigger_log_unavailable(b);
            Ok(())
        })
    }

    fn snap_unavailable(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::SnapUnavailable { n: n.clone() });
        self.snap_unavailable.insert(n.clone(), true);
        self.input(&n, |rn| {
            rn.mut_store().wl().trigger_snap_unavailable();
            Ok(())
        })
    }

    /// A local MsgPropose of two entries: a one-byte proposal, then the conf change c.
    fn propose_pair(&mut self, n: Node, c: CC) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::ProposePair {
            n: n.clone(),
            c: c.clone(),
        });
        let mut prop = Entry::default();
        prop.data = b"x".to_vec().into();
        let mut cc = Entry::default();
        cc.set_entry_type(EntryType::EntryConfChangeV2);
        cc.data = cc_v2(&c)
            .write_to_bytes()
            .map_err(|e| DriverError::Broken(e.to_string()))?
            .into();
        let mut m = Message::default();
        m.set_msg_type(MessageType::MsgPropose);
        m.set_entries(vec![prop, cc].into());
        self.input(&n, |rn| rn.raft.step(m))
    }

    /// A leader steps a local MsgReadIndex of `k` entries, the first holding context `c`
    /// (`k` of 0 has no entry, and `c` is then unused). Only a leader takes it, as in the model.
    /// An entry-less read at a leader that has committed in its term aborts the vendored build
    /// (R-03); the panic is not caught.
    fn read_entries(&mut self, n: Node, k: i64, c: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::ReadEntries { n: n.clone(), k, c });
        if self.raw(&n).raft.state != StateRole::Leader || (k == 0 && c != 0) {
            return Ok(Applied::Refused(
                "not a leader, or an unused context".into(),
            ));
        }
        let mut m = Message::default();
        m.set_msg_type(MessageType::MsgReadIndex);
        let mut entries = vec![];
        for i in 0..k {
            let mut e = Entry::default();
            // The second entry's data is not a context: raft-rs reads the first entry's.
            e.data = if i == 0 {
                ctx_bytes(c)
            } else {
                b"extra".to_vec()
            }
            .into();
            entries.push(e);
        }
        m.set_entries(entries.into());
        self.input(&n, |rn| rn.step(m))
    }

    /// A leader steps a local MsgPropose of `k` one-byte entries. `k` of 0 aborts the vendored
    /// build at raft-rs's `fatal!("stepped empty MsgProp")`; the panic is not caught.
    fn propose_entries(&mut self, n: Node, k: i64) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::ProposeEntries { n: n.clone(), k });
        if self.raw(&n).raft.state != StateRole::Leader {
            return Ok(Applied::Refused("not a leader".into()));
        }
        let mut m = Message::default();
        m.set_msg_type(MessageType::MsgPropose);
        let entries: Vec<Entry> = (0..k)
            .map(|_| {
                let mut e = Entry::default();
                e.data = b"x".to_vec().into();
                e
            })
            .collect();
        m.set_entries(entries.into());
        self.input(&n, |rn| rn.raft.step(m))
    }

    /// RawNode::on_entries_fetched with the context the application took.
    fn fetched(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Fetched { n: n.clone() });
        let Some(c) = self.fetch.remove(&n) else {
            return Ok(Applied::Refused("no fetch context".into()));
        };
        self.input(&n, |rn| {
            rn.on_entries_fetched(c);
            Ok(())
        })
    }

    /// Everything written so far is persisted: on_persist_ready(the last Ready's number), and
    /// the held messages go out.
    fn persist(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Persist { n: n.clone() });
        if self.instance != Instance::Persist {
            return Ok(Applied::Refused("Readys are persisted at once".into()));
        }
        let held = self.held.remove(&n).unwrap_or_default();
        let number = self.number.get(&n).copied();
        let log = &self.nodes[&n].raft.raft_log;
        let behind = log.persisted < log.last_index();
        if !behind && held.is_empty() {
            return Ok(Applied::Refused("nothing to persist".into()));
        }
        // What MemStorage holds is durable (`Disk::persist`).
        let w = self.written(&n)?;
        self.durable.insert(n.clone(), w);
        self.cache.remove(&n);
        let rn = self.raw(&n);
        if let Some(k) = number {
            rn.on_persist_ready(k);
        }
        for m in held {
            self.net.insert(seen(&m)?, m);
        }
        self.pump(&n)?;
        Ok(Applied::Took)
    }

    /// The application applies what it holds and advances the applied index.
    fn apply_entries(&mut self, n: Node) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::ApplyEntries { n: n.clone() });
        let ents = self.queued.remove(&n).unwrap_or_default();
        let rn = self.raw(&n);
        // A snapshot the storage holds and the application has not applied: the indices it
        // covers are no entries, so with nothing queued the application has only the
        // snapshot to apply (raft-rs's `applied` waits for `advance_apply_to`).
        let first = rn.raft.raft_log.first_index();
        let mut snapshot = None;
        if first > 1 && rn.raft.raft_log.applied < first - 1 {
            let term = rn
                .store()
                .term(first - 1)
                .map_err(|e| DriverError::Broken(e.to_string()))?;
            snapshot = Some((first - 1, term));
        }
        let Some(last) = ents.last().map(|e| e.index).or(snapshot.map(|(i, _)| i)) else {
            return Ok(Applied::Refused("nothing to apply".into()));
        };
        apply_conf_changes(rn, &ents)?;
        rn.advance_apply_to(last);
        let handed = self.applied.entry(n.clone()).or_default();
        handed.extend(snapshot);
        handed.extend(ents.iter().map(|e| (e.index, e.term)));
        self.pump(&n)?;
        Ok(Applied::Took)
    }

    fn deliver(&mut self, m: Msg) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::Deliver { m: m.clone() });
        self.hand_over(m)
    }

    /// `deliver` of a heartbeat response that acknowledges a read (`wide_read` gives it a name,
    /// so that a walk can hold such a message).
    fn deliver_echo(&mut self, m: Msg) -> Result<Applied, DriverError> {
        self.history
            .push(generated::Action::DeliverEcho { m: m.clone() });
        self.hand_over(m)
    }

    fn drop(&mut self, m: Msg) -> Result<Applied, DriverError> {
        self.history.push(generated::Action::Drop { m: m.clone() });
        Ok(match self.net.remove(&m) {
            Some(_) => Applied::Took,
            None => Applied::Refused("the network holds no such message".into()),
        })
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        let node = NODES
            .iter()
            .map(|n| Ok((n.clone(), self.observe_node(n)?)))
            .collect::<Result<Map<_, _>, DriverError>>()?;
        let disk = NODES
            .iter()
            .map(|n| {
                Ok((
                    n.clone(),
                    if self.instance == Instance::Persist {
                        Disk {
                            saved: self
                                .durable
                                .get(n)
                                .ok_or_else(|| DriverError::Broken("no durable cut".into()))?
                                .saved
                                .clone(),
                            cache: self
                                .cache
                                .get(n)
                                .map_or(vec![], |c| c.iter().map(|w| w.saved.clone()).collect()),
                        }
                    } else {
                        Disk {
                            saved: self.saved(n)?,
                            cache: vec![],
                        }
                    },
                ))
            })
            .collect::<Result<Map<_, _>, DriverError>>()?;
        Ok(Observation {
            node: Some(node),
            net: Some(self.net.keys().cloned().collect()),
            disk: Some(disk),
            // The application's policy (Pump's is always Handle).
            app: Some(
                NODES
                    .iter()
                    .map(|n| {
                        let policy = if self.defers(n) {
                            Policy::Defer
                        } else {
                            Policy::Handle
                        };
                        (n.clone(), Pump { policy })
                    })
                    .collect(),
            ),
            asks: Some(
                NODES
                    .iter()
                    .map(|n| (n.clone(), self.asks.get(n).cloned().unwrap_or_default()))
                    .collect(),
            ),
        })
    }
}
