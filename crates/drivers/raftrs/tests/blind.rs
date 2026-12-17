//! Blind runs for R-01 and R-07: inputs nobody aimed at them (generated walks, or witnesses of
//! spock's `--cover` goals) are driven against raft-rs, and the two Ready-stream monitors of
//! `eval/raftrs/known-bugs/ready.spock` watch every node, not just n1.
//!
//! - R-01 oracle: `read_commit`. Each node's journal of local read requests holds the highest
//!   commit of any node when the read was requested (the ghost floor); every ReadState the
//!   node hands out must be at or above the floor of the request it answers.
//! - R-07 oracle: `campaign_guard`. A node that is not promotable never starts an election.
//!
//! Both are checked by `spock trace check` on the projection, as the aimed tests do. The
//! driver's own panics are an oracle too. No strict conformance check against raftrs.spock
//! runs here: the monitors and the panic verdict are the oracles under test, and a model with
//! its member guard lifted (the guard challenge) would diverge on purpose.
//!
//! The monitor reads `eval/raftrs/blind/ready_wide.spock`, ready.spock with an alphabet wide
//! enough for the commit indexes of a long walk (`READY_SPEC` names another file). A journal the
//! monitor cannot read is a monitor error: counted per run, and it fails the job.
//!
//! Environment: `MONITOR_BIN`, `READY_SPEC`, `RAFTRS_MODEL` (the driver's instance), `RAFTRS_CHALLENGE=1`
//! (the driver stops refusing a campaign by a non-member, feature `test-removed-campaign`),
//! and for walks `RAFTRS_WALKS`, `RAFTRS_SEED0`, `RAFTRS_STEPS` (and `SPOCK_WALK_ARGS`), for
//! cases `RAFTRS_CASES` (a `spock check --cases` directory).
mod common;
#[path = "blind/history.rs"]
mod history;

use common::{Impl, root};
use harness::{Applied, Enabledness, Input, Run, Target};
use raftrs_driver::{
    Instance, RaftRs,
    generated::{Driver, Node, Raft, Role},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Stdio};
use std::sync::Mutex;

static PANIC_AT: Mutex<String> = Mutex::new(String::new());

fn remember_panic_site() {
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        eprintln!("panicked at {at}: {msg}");
        *PANIC_AT.lock().unwrap() = at;
    }));
}

fn input(name: &str, args: Value) -> Input {
    Input {
        action: format!("State::{name}"),
        args,
    }
}

#[derive(Serialize)]
struct Ticket {
    ctx: i64,
    floor: i64,
}

#[derive(Default, Serialize)]
struct Journal {
    tickets: Vec<Ticket>,
    done: usize,
}

#[derive(Serialize)]
struct Transport {
    seeded: bool,
}

#[derive(Serialize)]
struct State {
    app: Journal,
    tx: Transport,
    minimum: i64,
    index: i64,
    allowed: bool,
    started: bool,
    sent: bool,
}

/// A projection of the Ready stream onto ready.spock: one journal's events so far.
struct Projection {
    state: State,
    run: Run,
    answers: usize,
    attempts: usize,
}

impl Projection {
    fn new() -> Self {
        let state = State {
            app: Journal::default(),
            tx: Transport { seeded: false },
            minimum: 0,
            index: 0,
            allowed: false,
            started: false,
            sent: true,
        };
        Self {
            run: Run::new(&state),
            state,
            answers: 0,
            attempts: 0,
        }
    }

    fn event(&mut self, action: &str, args: Value, op: Value) {
        self.run
            .step_ops(&input(action, args), &self.state, Some(json!([op])));
    }

    /// A read request and the ReadState that answers it, as one pair of events: the pair
    /// is matched by the caller, so the journal never holds a request it cannot pair.
    fn answered(&mut self, ctx: i64, floor: i64, index: i64) {
        self.state.app.tickets.push(Ticket { ctx, floor });
        self.event(
            "read",
            json!([ctx, floor]),
            json!({"op":"request","args":[ctx,floor]}),
        );
        self.state.minimum = floor;
        self.state.app.done += 1;
        self.state.index = index;
        self.event(
            "ready",
            json!([ctx, index]),
            json!({"op":"answer","args":[ctx],"res":floor}),
        );
        self.answers += 1;
    }

    fn attempt(&mut self, promotable: bool, started: bool) {
        self.state.allowed = promotable;
        self.state.started = started;
        self.event(
            "attempt",
            json!([promotable, started]),
            json!({"op":"campaign","args":[promotable],"res":promotable}),
        );
        self.attempts += 1;
    }

    /// `Some((invariant, event))` for the first violated invariant, `None` for a match.
    fn check(&self) -> Result<Option<(String, usize)>, String> {
        self.check_with(&ready_spec())
    }

    /// [`Projection::check`] against another spec. An event the spec's alphabet does not take
    /// is a divergence, and a divergence is an `Err`; a violation earlier in the journal is
    /// reported first, as the monitor checks each prefix.
    fn check_with(&self, spec: &std::path::Path) -> Result<Option<(String, usize)>, String> {
        let mut child = Command::new(std::env::var_os("MONITOR_BIN").expect("MONITOR_BIN"))
            .args([
                "trace",
                "check",
                "--require-all-fields",
                "--json",
                "--model",
                "fixed",
            ])
            .arg(spec)
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), self.run.jsonl().as_bytes())
            .map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let report: Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| format!("monitor report: {e}: {}", String::from_utf8_lossy(&out.stdout)))?;
        let result = &report["outcome"];
        match result["kind"].as_str() {
            Some("matches") => Ok(None),
            Some("invariant") => Ok(Some((
                result["name"].as_str().unwrap_or_default().to_string(),
                result["line"].as_u64().unwrap_or_default() as usize,
            ))),
            _ => Err(format!("monitor outcome {result}")),
        }
    }
}

fn ready_spec() -> std::path::PathBuf {
    root().join(
        std::env::var("READY_SPEC").unwrap_or_else(|_| "eval/raftrs/blind/ready_wide.spock".into()),
    )
}

type Nodes = BTreeMap<Node, Raft>;

fn name(n: &Node) -> String {
    serde_json::to_value(n).unwrap().as_str().unwrap().to_string()
}

fn nodes(target: &Impl) -> Nodes {
    target.0.observe().unwrap().node.unwrap().0
}

/// A local read request: its context, its ghost floor, and what the cluster looked like.
struct Req {
    ctx: i64,
    floor: i64,
    /// The input that made it (a count of taken inputs, from 1).
    step: usize,
    /// Whether a newer leader passed the node's term, and whether any node's term did.
    stale: bool,
    outdated: bool,
    view: Value,
}

/// Each node's role, term and commit.
fn view(all: &Nodes) -> Value {
    Value::Object(
        all.iter()
            .map(|(n, r)| (name(n), json!({"role": r.role, "term": r.term, "commit": r.commit})))
            .collect(),
    )
}

/// A node whose term some node has passed.
fn outdated(n: &Node, all: &Nodes) -> bool {
    all.values().map(|o| o.term).max().unwrap_or(0) > all[n].term
}

/// What one node's current leadership has asked for and not yet been answered.
#[derive(Default)]
struct Reads {
    term: i64,
    /// Handed ReadStates already looked at (an index into `Raft::reads`).
    seen: usize,
    /// Unanswered local requests of this leadership, oldest first.
    tickets: Vec<Req>,
    used: BTreeSet<i64>,
    journal: Option<Projection>,
}

#[derive(Default, Clone, Debug, Serialize)]
struct Stats {
    steps: usize,
    reads: usize,
    answered: usize,
    unmatched: usize,
    stale_reads: usize,
    stale_reuse: usize,
    stale_answers: usize,
    attempts: usize,
    nonpromotable_steps: usize,
    /// Elections started by a node that was not promotable, by what it was in its own view.
    unpromotable_learner: usize,
    unpromotable_voter: usize,
    /// Neither a learner nor a voter in the node's own configuration: a removed node.
    unpromotable_removed: usize,
    probes: usize,
    probe_starts: usize,
    /// Answers below their floor, by what the answering node was: at the request or at the
    /// answer a leader a newer leader had passed (`stale`), else a node some node's term had
    /// passed (`outdated`), else current. Every one is a `read_commit` violation.
    below_floor: usize,
    below_floor_stale: usize,
    below_floor_outdated: usize,
    below_floor_current: usize,
    /// The probe's starts, classified as the attempts are.
    probe_learner: usize,
    probe_voter: usize,
    probe_removed: usize,
    /// The largest read floor and ReadState index of any answered read.
    max_floor: i64,
    max_index: i64,
}

/// What a node that is not promotable is, in its own configuration.
enum Unpromotable {
    Learner,
    Voter,
    Removed,
}

fn unpromotable(r: &Raft, n: &Node) -> Unpromotable {
    if r.learners.contains(n) || r.learners_next.contains(n) {
        Unpromotable::Learner
    } else if r.voters.contains(n) || r.voters_out.contains(n) {
        Unpromotable::Voter
    } else {
        Unpromotable::Removed
    }
}

/// What a node was in its own view before an input offered it a campaign: a node that is
/// leading, a voter that can stand, or one of the three ways of not being promotable. Only a
/// `Removed` node that starts an election is R-07; a `Learner` that does is a different
/// finding, and a `Leader` is not refused by the model's guard at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Standing {
    Leader,
    Promotable,
    Learner,
    Voter,
    Removed,
}

fn standing(r: &Raft, n: &Node) -> Standing {
    if r.role == Role::Leader {
        Standing::Leader
    } else if r.learners.contains(n) || r.learners_next.contains(n) {
        Standing::Learner
    } else if r.voters.contains(n) || r.voters_out.contains(n) {
        if r.promotable {
            Standing::Promotable
        } else {
            Standing::Voter
        }
    } else {
        Standing::Removed
    }
}

fn campaigning(r: &Raft) -> bool {
    matches!(r.role, Role::PreCandidate | Role::Candidate)
}

impl Stats {
    fn add(&mut self, o: &Stats) {
        self.steps += o.steps;
        self.reads += o.reads;
        self.answered += o.answered;
        self.unmatched += o.unmatched;
        self.stale_reads += o.stale_reads;
        self.stale_reuse += o.stale_reuse;
        self.stale_answers += o.stale_answers;
        self.attempts += o.attempts;
        self.nonpromotable_steps += o.nonpromotable_steps;
        self.unpromotable_learner += o.unpromotable_learner;
        self.unpromotable_voter += o.unpromotable_voter;
        self.unpromotable_removed += o.unpromotable_removed;
        self.probes += o.probes;
        self.probe_starts += o.probe_starts;
        self.probe_learner += o.probe_learner;
        self.probe_voter += o.probe_voter;
        self.probe_removed += o.probe_removed;
        self.below_floor += o.below_floor;
        self.below_floor_stale += o.below_floor_stale;
        self.below_floor_outdated += o.below_floor_outdated;
        self.below_floor_current += o.below_floor_current;
        self.max_floor = self.max_floor.max(o.max_floor);
        self.max_index = self.max_index.max(o.max_index);
    }
}

/// A leader whose term a newer leader has passed, and who does not know it yet.
fn stale(n: &Node, all: &Nodes) -> bool {
    let r = &all[n];
    r.role == Role::Leader
        && all
            .values()
            .any(|o| o.role == Role::Leader && o.term > r.term)
}

struct Watch {
    reads: BTreeMap<Node, Reads>,
    finished: Vec<(String, Projection)>,
    attempts: Projection,
    /// Campaigns the guard would have refused, offered on a clone (RAFTRS_PROBE=1).
    probes: Projection,
    stats: Stats,
    /// One record per answer below its floor.
    details: Vec<Value>,
}

impl Watch {
    fn new(start: &Nodes) -> Self {
        Self {
            reads: start.keys().map(|n| (n.clone(), Reads::default())).collect(),
            finished: vec![],
            attempts: Projection::new(),
            probes: Projection::new(),
            stats: Stats::default(),
            details: vec![],
        }
    }

    /// A campaign input offered to a non-promotable node on a clone of the target: what
    /// `before` and `after` are of that clone.
    fn probed(&mut self, n: &Node, before: &Nodes, after: &Nodes) {
        let campaigning = |r: &Raft| matches!(r.role, Role::PreCandidate | Role::Candidate);
        if campaigning(&after[n]) && !campaigning(&before[n]) {
            self.probes.attempt(before[n].promotable, true);
            self.stats.probe_starts += 1;
            match unpromotable(&before[n], n) {
                Unpromotable::Learner => self.stats.probe_learner += 1,
                Unpromotable::Voter => self.stats.probe_voter += 1,
                Unpromotable::Removed => self.stats.probe_removed += 1,
            }
        }
    }

    /// Looks at one taken input: what each node observed before and after.
    fn took(&mut self, i: &Input, before: &Nodes, after: &Nodes) {
        self.stats.steps += 1;
        let floor = before.values().map(|r| r.commit).max().unwrap_or(0);
        for (n, a) in after {
            let b = &before[n];
            let was_stale = stale(n, before);
            let slot = self.reads.get_mut(n).unwrap();
            // A new leadership, or a restart, drops the requests of the old one.
            if a.role != Role::Leader
                || a.term != slot.term
                || a.handed < b.handed
                || a.reads.len() < slot.seen
            {
                if let Some(p) = slot.journal.take() {
                    self.finished.push((name(n), p));
                }
                slot.tickets.clear();
                slot.used.clear();
                slot.term = a.term;
                slot.seen = if a.handed < b.handed || a.reads.len() < slot.seen {
                    0
                } else {
                    slot.seen
                };
            }
            // A request: the read input grew what the leader holds for it.
            if i.action == "State::read" && serde_json::from_value::<Node>(i.args[0].clone()).ok().as_ref() == Some(n) {
                let held = |r: &Raft| r.read_queue.len() + r.postponed.len() + r.reads.len();
                if a.role == Role::Leader && held(a) == held(b) + 1 {
                    let ctx = i.args[1].as_i64().unwrap_or_default();
                    slot.tickets.push(Req {
                        ctx,
                        floor,
                        step: self.stats.steps,
                        stale: was_stale,
                        outdated: outdated(n, after),
                        view: view(after),
                    });
                    self.stats.reads += 1;
                    if was_stale {
                        self.stats.stale_reads += 1;
                        if slot.used.contains(&ctx) {
                            self.stats.stale_reuse += 1;
                        }
                    }
                    slot.used.insert(ctx);
                }
            }
            // Answers: the ReadStates handed out by this input.
            let end = usize::try_from(a.handed).unwrap_or(0).min(a.reads.len());
            for rs in a.reads.get(slot.seen..end).unwrap_or_default() {
                match slot.tickets.iter().position(|t| t.ctx == rs.ctx) {
                    Some(k) if a.role == Role::Leader => {
                        let req = slot.tickets.remove(k);
                        let (ctx, floor) = (req.ctx, req.floor);
                        slot.journal
                            .get_or_insert_with(Projection::new)
                            .answered(ctx, floor, rs.index);
                        if rs.index < floor {
                            let stale = req.stale || was_stale;
                            let late = !stale && (req.outdated || outdated(n, before));
                            self.stats.below_floor += 1;
                            self.stats.below_floor_stale += usize::from(stale);
                            self.stats.below_floor_outdated += usize::from(late);
                            self.stats.below_floor_current += usize::from(!stale && !late);
                            self.details.push(json!({
                                "node": name(n), "ctx": ctx, "floor": floor, "index": rs.index,
                                "requested_at": req.step, "answered_at": self.stats.steps,
                                "stale_leader_at_request": req.stale, "stale_leader_at_answer": was_stale,
                                "outdated_at_request": req.outdated, "outdated_at_answer": outdated(n, before),
                                "at_request": req.view, "before_answer": view(before), "after_answer": view(after),
                            }));
                        }
                        self.stats.answered += 1;
                        self.stats.max_floor = self.stats.max_floor.max(floor);
                        self.stats.max_index = self.stats.max_index.max(rs.index);
                        if was_stale {
                            self.stats.stale_answers += 1;
                        }
                    }
                    _ => self.stats.unmatched += 1,
                }
            }
            slot.seen = end.max(slot.seen);
            // An election started by anything this input did to the node.
            let campaigning = |r: &Raft| matches!(r.role, Role::PreCandidate | Role::Candidate);
            if campaigning(a) && !campaigning(b) {
                self.attempts.attempt(b.promotable, true);
                self.stats.attempts += 1;
                if !b.promotable {
                    match unpromotable(b, n) {
                        Unpromotable::Learner => self.stats.unpromotable_learner += 1,
                        Unpromotable::Voter => self.stats.unpromotable_voter += 1,
                        Unpromotable::Removed => self.stats.unpromotable_removed += 1,
                    }
                }
            }
            if !a.promotable && a.role != Role::Leader {
                self.stats.nonpromotable_steps += 1;
            }
        }
    }

    /// Runs the monitor over every journal: the violated invariants as (invariant, journal,
    /// event), the monitor errors, the stats, and the events of each violated journal.
    fn verdicts(mut self) -> Verdicts {
        for (n, slot) in std::mem::take(&mut self.reads) {
            if let Some(p) = slot.journal {
                self.finished.push((name(&n), p));
            }
        }
        let mut violated = vec![];
        let mut errors = vec![];
        let mut journals = vec![];
        let mut all: Vec<(String, &Projection)> =
            self.finished.iter().map(|(n, p)| (n.clone(), p)).collect();
        if self.attempts.attempts > 0 {
            all.push(("attempts".into(), &self.attempts));
        }
        if self.probes.attempts > 0 {
            all.push(("probes".into(), &self.probes));
        }
        for (label, p) in all {
            match p.check() {
                Ok(None) => {}
                Ok(Some((invariant, event))) => {
                    journals.push((label.clone(), p.run.jsonl()));
                    violated.push((invariant, label, event));
                }
                Err(e) => errors.push(format!("{label}: {e}")),
            }
        }
        Verdicts {
            violated,
            errors,
            stats: self.stats,
            journals,
            details: self.details,
        }
    }
}

struct Verdicts {
    violated: Vec<(String, String, usize)>,
    errors: Vec<String>,
    stats: Stats,
    journals: Vec<(String, String)>,
    details: Vec<Value>,
}

enum Stop {
    End,
    /// The driver refused an input of the prefix that the model enabled.
    Refused(usize, String),
    /// The driver cannot give an input of the prefix to raft-rs. Neither a refusal nor a miss:
    /// the experiment is invalid.
    Unsupported(usize, String),
    /// raft-rs aborted inside the driver call: (step, panic site).
    Panic(usize, String),
    Error(String),
}

/// What the implementation did with the final input of a case, the one the model refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Fate {
    Took,
    /// An explicit refusal. `unchanged` is whether the observed state and the operations the
    /// driver reports are exactly what they were before the attempt.
    Refused { unchanged: bool },
    /// The driver could not give the input to raft-rs.
    Unsupported,
}

impl Fate {
    fn label(&self) -> &'static str {
        match self {
            Fate::Took => "taken",
            Fate::Refused { unchanged: true } => "refused",
            Fate::Refused { unchanged: false } => "refused_changed",
            Fate::Unsupported => "unsupported",
        }
    }
}

/// What the model says of the final input after the observed prefix (plan section 6, steps 4
/// and 5), asked of every state the prefix could have left the model in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ModelSays {
    /// Not asked: the case does not claim a model refusal.
    NotAsked,
    /// Disabled in every state, and there is one.
    Disables,
    /// Enabled in every state: the case does not describe a refusal.
    Enables,
    /// Enabled in some states, or the model could name none.
    Undecided,
    /// The observed prefix itself fails the model.
    PrefixFails,
}

/// The verdicts of plan section 6. A case can earn several (an input taken against a model
/// refusal that also fires an oracle is both a conformance and an oracle finding).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Verdict {
    /// An explicit refusal, state and operations unchanged, nothing fired.
    Clean,
    /// The input was taken where the model refuses it, or a refusal changed something.
    ConformanceFinding,
    /// A Vrai oracle (a Ready monitor) fired.
    OracleFinding,
    /// raft-rs aborted.
    ImplementationFailure,
    /// The prefix was refused, or the observed prefix diverges from the model.
    PrefixFailure,
    /// An unsupported input, a missing probe, a malformed case, a driver or monitor failure,
    /// or a case that does not describe a model refusal.
    InvalidExperiment,
    /// The model does not decide the final input's enabledness.
    Inconclusive,
}

/// What a case showed, for [`classify`].
struct Evidence<'a> {
    stop: &'a Stop,
    /// The final input's fate; None when the case had none or the run stopped before it.
    fate: Option<&'a Fate>,
    model: &'a ModelSays,
    /// Whether the case is a claim of a model refusal, whose final input must be there.
    expects_refusal: bool,
    /// Invariants of the monitors that fired.
    oracles: usize,
    monitor_errors: usize,
}

fn classify(e: &Evidence) -> BTreeSet<Verdict> {
    let mut v = BTreeSet::new();
    if e.monitor_errors > 0 {
        v.insert(Verdict::InvalidExperiment);
    }
    if e.oracles > 0 {
        v.insert(Verdict::OracleFinding);
    }
    match e.stop {
        Stop::End => {}
        Stop::Refused(..) => {
            v.insert(Verdict::PrefixFailure);
        }
        Stop::Unsupported(..) | Stop::Error(_) => {
            v.insert(Verdict::InvalidExperiment);
        }
        Stop::Panic(..) => {
            v.insert(Verdict::ImplementationFailure);
        }
    }
    if !matches!(e.stop, Stop::End | Stop::Panic(..)) || !e.expects_refusal {
        if v.is_empty() {
            v.insert(Verdict::Clean);
        }
        return v;
    }
    match (e.fate, e.model) {
        _ if matches!(e.stop, Stop::Panic(..)) => {}
        (_, ModelSays::PrefixFails) => {
            v.insert(Verdict::PrefixFailure);
        }
        (_, ModelSays::Undecided) => {
            v.insert(Verdict::Inconclusive);
        }
        (_, ModelSays::Enables | ModelSays::NotAsked) => {
            v.insert(Verdict::InvalidExperiment);
        }
        (None, ModelSays::Disables) | (Some(Fate::Unsupported), ModelSays::Disables) => {
            v.insert(Verdict::InvalidExperiment);
        }
        (Some(Fate::Took), ModelSays::Disables)
        | (Some(Fate::Refused { unchanged: false }), ModelSays::Disables) => {
            v.insert(Verdict::ConformanceFinding);
        }
        (Some(Fate::Refused { unchanged: true }), ModelSays::Disables) => {}
    }
    if v.is_empty() {
        v.insert(Verdict::Clean);
    }
    v
}

/// What an attempt at the case's final input showed about a campaign, which is R-07 only
/// when the target was a removed node and the attempt started its election.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Attempt {
    standing: Option<Standing>,
    /// The election the attempt started on its target.
    started: bool,
    /// The attempts journal violated `campaign_guard` at this step and not before it.
    oracle: bool,
    /// The journal had already violated `campaign_guard` before this step, which hides whether
    /// the attempt violated it too: the attempt is neither a hit nor a miss, and is counted.
    masked: bool,
}

impl Attempt {
    fn removed_hit(&self) -> bool {
        self.started && self.oracle && !self.masked && self.standing == Some(Standing::Removed)
    }

    fn learner_hit(&self) -> bool {
        self.started && self.oracle && !self.masked && self.standing == Some(Standing::Learner)
    }
}

struct Report {
    stop: Stop,
    violated: Vec<(String, String, usize)>,
    errors: Vec<String>,
    stats: Stats,
    /// The monitor's input for each journal that violated an invariant: (journal, JSONL).
    journals: Vec<(String, String)>,
    /// What each answer below its floor looked like.
    details: Vec<Value>,
    /// The final input's fate in a witness.
    probe: Option<Fate>,
    model: ModelSays,
    attempt: Attempt,
}

/// Takes the prefix `inputs` and then the final input `probe` on a fresh raft-rs, with the
/// monitors watching. With `strict`, the observed prefix is checked against the model and the
/// final input must be disabled in every state it could have left the model in (the replay
/// model's `spec()`), and a refusal is judged on whether it changed anything.
fn drive(
    model: &str,
    inputs: &[Input],
    probe: Option<&Input>,
    challenge: bool,
    strict: bool,
) -> Report {
    let instance = Instance::of_model(model).expect("an instance the driver runs");
    let mut target = Impl(RaftRs::start(instance).expect("start raft-rs"));
    #[cfg(feature = "test-removed-campaign")]
    {
        target.0.challenge_guard = challenge;
    }
    #[cfg(not(feature = "test-removed-campaign"))]
    assert!(!challenge, "the guard challenge needs --features test-removed-campaign");
    let probing = std::env::var("RAFTRS_PROBE").as_deref() == Ok("1");
    let mut watch = Watch::new(&nodes(&target));
    let mut sample =
        (std::env::var("HISTORY_SAMPLE").as_deref() == Ok("1")).then(Vec::new);
    let mut stop = Stop::End;
    let mut fate = None;
    let mut says = ModelSays::NotAsked;
    let mut attempt = Attempt::default();
    let mut run = None;
    if strict {
        match target.observe() {
            Ok(initial) => run = Some(Run::new(&initial)),
            Err(e) => stop = Stop::Error(format!("observing the start: {e:?}")),
        }
    }
    'drive: for (k, i) in inputs.iter().chain(probe).enumerate() {
        if !matches!(stop, Stop::End) {
            break;
        }
        let is_probe = k >= inputs.len();
        let before = nodes(&target);
        let before_observed = if is_probe && strict {
            match target.observe() {
                Ok(observed) => Some(observed),
                Err(e) => {
                    stop = Stop::Error(format!("observing before the final input: {e:?}"));
                    break 'drive;
                }
            }
        } else {
            None
        };
        let campaign_guard = |p: &Projection| {
            p.attempts > 0
                && matches!(p.check(), Ok(Some((name, _))) if name == CAMPAIGN_GUARD)
        };
        let oracle_before = is_probe && campaign_guard(&watch.attempts);
        attempt.masked = oracle_before;
        if is_probe && strict {
            says = match run
                .as_ref()
                .map(|run| harness::enabledness(&spec(), model, run, i))
            {
                Some(Ok(Enabledness::Disabled { .. })) => ModelSays::Disables,
                Some(Ok(Enabledness::Enabled { .. })) => ModelSays::Enables,
                Some(Ok(Enabledness::Undecided { .. })) => ModelSays::Undecided,
                Some(Ok(Enabledness::Before(_))) => ModelSays::PrefixFails,
                Some(Err(e)) => {
                    stop = Stop::Error(format!("asking the model: {e}"));
                    break 'drive;
                }
                None => ModelSays::NotAsked,
            };
        }
        let target_node = serde_json::from_value::<Node>(i.args[0].clone()).ok();
        if is_probe && i.action == "State::campaign" {
            attempt.standing = target_node.as_ref().and_then(|n| before.get(n).map(|r| standing(r, n)));
        }
        match catch_unwind(AssertUnwindSafe(|| target.apply(i))) {
            Ok(Ok(Applied::Took)) => {
                let after = nodes(&target);
                if let Some(events) = &mut sample {
                    history::sample(events, i, &before, &after);
                }
                watch.took(i, &before, &after);
                if is_probe {
                    fate = Some(Fate::Took);
                    if i.action == "State::campaign" {
                        if let Some(n) = &target_node {
                            attempt.started = campaigning(&after[n]) && !campaigning(&before[n]);
                        }
                        attempt.oracle = !oracle_before && campaign_guard(&watch.attempts);
                    }
                }
                if let Some(run) = run.as_mut()
                    && !is_probe
                {
                    match target.observe() {
                        Ok(observed) => run.step_ops(i, &observed, target.ops()),
                        Err(e) => {
                            stop = Stop::Error(format!("step {k}: observing: {e:?}"));
                            break 'drive;
                        }
                    }
                }
                if probing {
                    for (n, r) in &after {
                        if r.promotable || r.role == Role::Leader {
                            continue;
                        }
                        let mut clone = target.clone();
                        watch.stats.probes += 1;
                        let _ = catch_unwind(AssertUnwindSafe(|| {
                            clone.apply(&input("campaign", json!([n])))
                        }));
                        watch.probed(n, &after, &nodes(&clone));
                    }
                }
            }
            Ok(Ok(Applied::Refused(why))) => {
                if is_probe {
                    let unchanged = match &before_observed {
                        Some(was) => match target.observe() {
                            Ok(now) => {
                                &now == was && target.ops().is_none_or(|ops| ops == json!([]))
                            }
                            Err(e) => {
                                stop = Stop::Error(format!("observing after the refusal: {e:?}"));
                                break 'drive;
                            }
                        },
                        // Not asked to judge: a refusal is a refusal.
                        None => true,
                    };
                    fate = Some(Fate::Refused { unchanged });
                } else {
                    stop = Stop::Refused(k, why);
                }
            }
            Ok(Ok(Applied::Unsupported(why))) => {
                if is_probe {
                    fate = Some(Fate::Unsupported);
                } else {
                    stop = Stop::Unsupported(k, why);
                }
            }
            Ok(Err(e)) => {
                stop = Stop::Error(format!("step {k}: {e:?}"));
            }
            Err(_) => {
                stop = Stop::Panic(k, PANIC_AT.lock().unwrap().clone());
            }
        }
    }
    if let Some(events) = sample {
        eprintln!("HISTORY-SAMPLE {}", json!({"complete":matches!(stop, Stop::End), "events":events}));
    }
    let v = watch.verdicts();
    Report {
        stop,
        violated: v.violated,
        errors: v.errors,
        stats: v.stats,
        journals: v.journals,
        details: v.details,
        probe: fate,
        model: says,
        attempt,
    }
}

fn env<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn model() -> String {
    std::env::var("RAFTRS_MODEL").unwrap_or_else(|_| "wide".into())
}

fn challenge() -> bool {
    std::env::var("RAFTRS_CHALLENGE").as_deref() == Ok("1")
}

const READ_COMMIT: &str = "State::read_commit";
const CAMPAIGN_GUARD: &str = "State::campaign_guard";

fn hit(r: &Report, oracle: &str) -> bool {
    r.violated.iter().any(|(i, _, _)| i == oracle)
}

/// Tallies of a run over many inputs, printed as one summary line.
#[derive(Default)]
struct Tally {
    runs: u64,
    stats: Stats,
    first: BTreeMap<String, u64>,
    hits: BTreeMap<String, u64>,
    stopped: BTreeMap<String, u64>,
    first_stop: BTreeMap<String, u64>,
    walk_errors: u64,
    /// Journals the monitor could not check. Any is a failed run.
    monitor_errors: u64,
    /// Cases by verdict (plan section 6), in total and by the action of the case's final input.
    verdicts: BTreeMap<String, u64>,
    by_action: BTreeMap<String, BTreeMap<String, u64>>,
    /// Cases by the action of their final input (a case earns several verdicts, so the counts
    /// of `by_action` are not case counts).
    cases_by_action: BTreeMap<String, u64>,
    /// Final campaigns whose verdict on `campaign_guard` an earlier hit of the prefix hid.
    masked_campaigns: u64,
    /// Final campaign inputs that started an election, by what their target was before it.
    campaigns_started: BTreeMap<String, u64>,
}

impl Tally {
    fn note(&mut self, at: u64, r: &Report) {
        self.runs += 1;
        self.stats.add(&r.stats);
        let mut found: Vec<String> = r.violated.iter().map(|(i, _, _)| i.clone()).collect();
        found.sort();
        found.dedup();
        for f in found {
            *self.hits.entry(f.clone()).or_default() += 1;
            self.first.entry(f).or_insert(at);
        }
        let why = match &r.stop {
            Stop::End => None,
            Stop::Refused(..) => Some("refused".to_string()),
            Stop::Unsupported(..) => Some("unsupported".to_string()),
            Stop::Panic(_, site) => Some(format!("panic {site}")),
            Stop::Error(_) => Some("error".to_string()),
        };
        if let Some(why) = why {
            *self.stopped.entry(why.clone()).or_default() += 1;
            self.first_stop.entry(why).or_insert(at);
        }
        self.monitor_errors += r.errors.len() as u64;
        for e in &r.errors {
            eprintln!("monitor error at {at}: {e}");
        }
    }

    /// Counts the verdicts of one case, whose final input's action is `action`, and what its
    /// campaign attempt showed.
    fn judged(&mut self, action: &str, verdicts: &BTreeSet<Verdict>, attempt: &Attempt) {
        *self.cases_by_action.entry(action.to_string()).or_default() += 1;
        if attempt.masked {
            self.masked_campaigns += 1;
        }
        for v in verdicts {
            let key = serde_json::to_value(v).unwrap().as_str().unwrap().to_string();
            *self.verdicts.entry(key.clone()).or_default() += 1;
            *self.by_action.entry(action.to_string()).or_default().entry(key).or_default() += 1;
        }
        if attempt.started {
            let key = serde_json::to_value(attempt.standing).unwrap().as_str().unwrap_or("?").to_string();
            *self.campaigns_started.entry(key).or_default() += 1;
        }
        if attempt.removed_hit() {
            *self.hits.entry("R-07 (a removed node's campaign started an election)".into()).or_default() += 1;
        }
        if attempt.learner_hit() {
            *self.hits.entry("learner campaign (not R-07)".into()).or_default() += 1;
        }
    }

    fn print(&self, label: Value) {
        eprintln!(
            "BLIND-SUMMARY {}",
            json!({
                "run": label,
                "runs": self.runs,
                "walk_errors": self.walk_errors,
                "monitor_errors": self.monitor_errors,
                "stats": self.stats,
                "first": self.first,
                "hits": self.hits,
                "stopped": self.stopped,
                "first_stop": self.first_stop,
                "verdicts": self.verdicts,
                "by_action": self.by_action,
                "cases_by_action": self.cases_by_action,
                "masked_campaigns": self.masked_campaigns,
                "campaigns_started": self.campaigns_started,
            })
        );
    }
}

fn spec() -> std::path::PathBuf {
    root().join("specs/raftrs/raftrs.spock")
}

/// Seeded walks of `RAFTRS_MODEL` (weights from `SPOCK_WALK_ARGS`, else uniform).
#[test]
#[ignore = "hosted blind campaign"]
fn blind_walks() {
    remember_panic_site();
    let walks: u64 = env("RAFTRS_WALKS", 100);
    let first: u64 = env("RAFTRS_SEED0", 0);
    let steps: u32 = env("RAFTRS_STEPS", 60);
    // S60 (eval/RULE.md v4, item 4): each walk draws its own action mask, weights and length.
    let swarm: Vec<String> = std::env::var("RAFTRS_SWARM")
        .map(|a| a.split(',').map(|a| format!("State::{a}")).collect())
        .unwrap_or_default();
    let mut tally = Tally::default();
    let mut shown: std::collections::BTreeSet<String> = Default::default();
    for seed in first..first + walks {
        let walked = if swarm.is_empty() {
            harness::shrink::walk(&spec(), &model(), seed, steps)
        } else {
            let (weights, len) = harness::eval::swarm(&swarm, seed);
            harness::shrink::walk_weighted(&spec(), &model(), seed, len, &weights)
        };
        let inputs = match walked {
            Ok((inputs, _)) if inputs.is_empty() => {
                tally.walk_errors += 1;
                if tally.walk_errors <= 3 {
                    eprintln!("walk {seed}: empty walk");
                }
                continue;
            }
            Ok((inputs, _)) => inputs,
            Err(e) => {
                tally.walk_errors += 1;
                if tally.walk_errors <= 3 {
                    eprintln!("walk {seed}: no walk: {e}");
                }
                continue;
            }
        };
        let report = drive(&model(), &inputs, None, challenge(), false);
        let found = !report.violated.is_empty() || matches!(report.stop, Stop::Panic(..));
        if found {
            eprintln!(
                "walk {seed}: {} inputs, {:?}, stop {}, stats {:?}",
                inputs.len(),
                report.violated,
                match &report.stop {
                    Stop::Panic(k, at) => format!("panic at step {k} ({at})"),
                    Stop::Refused(k, why) => format!("refused at step {k}: {why}"),
                    Stop::Unsupported(k, why) => format!("unsupported at step {k}: {why}"),
                    Stop::Error(e) => e.clone(),
                    Stop::End => "end".into(),
                },
                report.stats
            );
            // Every R-01 hit is shown whole, with its read steps and the journal the monitor
            // read; other oracles show their first hit.
            let r01 = report.violated.iter().any(|(oracle, _, _)| oracle == READ_COMMIT);
            let new_oracle = report
                .violated
                .iter()
                .fold(false, |any, (oracle, _, _)| shown.insert(oracle.clone()) || any);
            if r01 {
                let reads: Vec<Value> = inputs
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| i.action == "State::read")
                    .map(|(k, i)| json!({"step": k, "node": i.args[0], "ctx": i.args[1]}))
                    .collect();
                eprintln!("HIT-READS walk {seed} {}", json!(reads));
                for d in &report.details {
                    eprintln!("HIT-DETAIL walk {seed} {d}");
                }
                for (label, jsonl) in &report.journals {
                    eprintln!("HIT-JOURNAL walk {seed} {label} {}", json!(jsonl.lines().collect::<Vec<_>>()));
                }
            }
            if r01 || new_oracle {
                let lines: Vec<String> = inputs
                    .iter()
                    .map(|i| json!({"action": i.action, "args": i.args}).to_string())
                    .collect();
                eprintln!("HIT-INPUTS walk {seed} {}", json!(lines));
            }
        }
        tally.note(seed, &report);
    }
    tally.print(json!({"mode": "walks", "model": model(), "challenge": challenge(),
        "probe": std::env::var("RAFTRS_PROBE").unwrap_or_default(),
        "walks": walks, "seed0": first, "steps": steps,
        "args": std::env::var("SPOCK_WALK_ARGS").unwrap_or_default()}));
    assert_eq!(tally.monitor_errors, 0, "journals the monitor could not check");
}

/// Witnesses of `spock check --cover FAMILY --cases DIR` (`RAFTRS_CASES`), replayed on
/// `RAFTRS_MODEL`; a case's last input, when it expects a refusal, is the probe.
#[test]
#[ignore = "hosted blind campaign"]
fn blind_cases() {
    remember_panic_site();
    let dir = std::path::PathBuf::from(std::env::var("RAFTRS_CASES").expect("RAFTRS_CASES"));
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| p.file_name().is_some_and(|f| f != "goals.json"))
        .collect();
    files.sort();
    let mut families: BTreeMap<String, Tally> = BTreeMap::new();
    let mut probes: BTreeMap<String, u64> = BTreeMap::new();
    let mut undrivable = 0u64;
    for (k, path) in files.iter().enumerate() {
        let case: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let family = case["family"].as_str().unwrap_or("?").to_string();
        let id = format!(
            "{}#{}",
            case["action"].as_str().unwrap_or("?"),
            case["goal"].as_str().unwrap_or("?")
        );
        if family == "history" {
            panic!("history needs prefix and keyed replay through just history-cases");
        }
        let refusals = family == NEGATED;
        let tally = families.entry(family.clone()).or_default();
        let invalid = |tally: &mut Tally, why: &str| {
            eprintln!("case {id} ({family}): invalid experiment: {why}");
            let verdicts = BTreeSet::from([Verdict::InvalidExperiment]);
            tally.runs += 1;
            tally.judged(case["action"].as_str().unwrap_or("?"), &verdicts, &Attempt::default());
        };
        if case["drivable"] == false {
            undrivable += 1;
            if refusals {
                invalid(tally, "the case is not drivable");
            }
            continue;
        }
        let (taken, probe) = match parse_case(&case, refusals) {
            Ok(parsed) => parsed,
            Err(why) => {
                invalid(tally, &why);
                continue;
            }
        };
        let report = drive(&model(), &taken, probe.as_ref(), challenge(), refusals);
        if let (Some(fate), Some(i)) = (&report.probe, &probe) {
            *probes.entry(format!("{} {}", i.action, fate.label())).or_default() += 1;
        }
        let fired = !report.violated.is_empty() || matches!(report.stop, Stop::Panic(..));
        tally.note(k as u64 + 1, &report);
        if refusals {
            let verdicts = classify(&Evidence {
                stop: &report.stop,
                fate: report.probe.as_ref(),
                model: &report.model,
                expects_refusal: true,
                oracles: report.violated.len(),
                monitor_errors: report.errors.len(),
            });
            let action = probe.as_ref().map_or("?", |i| i.action.as_str());
            tally.judged(action, &verdicts, &report.attempt);
            if verdicts != BTreeSet::from([Verdict::Clean]) {
                eprintln!(
                    "case {id} ({family}): {verdicts:?} fate {:?} model {:?} attempt {:?} oracles {:?} stop {}",
                    report.probe,
                    report.model,
                    report.attempt,
                    report.violated,
                    match &report.stop {
                        Stop::End => "end".to_string(),
                        Stop::Refused(k, why) => format!("prefix refused at step {k}: {why}"),
                        Stop::Unsupported(k, why) => format!("prefix unsupported at step {k}: {why}"),
                        Stop::Panic(k, at) => format!("panic at step {k} ({at})"),
                        Stop::Error(e) => e.clone(),
                    }
                );
            }
        } else if fired {
            eprintln!("case {id} ({family}): {:?}", report.violated);
        }
    }
    for (family, tally) in &families {
        tally.print(json!({"mode": "cases", "family": family, "model": model(),
            "challenge": challenge(), "cases": files.len(), "undrivable": undrivable,
            "probes": probes}));
    }
    let unread: u64 = families.values().map(|t| t.monitor_errors).sum();
    assert_eq!(unread, 0, "journals the monitor could not check");
}

/// The case family of `spock check --cover negated-guards`: its last input is one the model
/// refuses.
const NEGATED: &str = "negated_guard";

/// The prefix and the final input of a case. A refusal case (`strict`) must be inputs that
/// are all `taken` and then exactly one `refused`, last: anything else is not the case the
/// family writes. Other families keep their last non-`taken` input as the probe.
fn parse_case(case: &Value, strict: bool) -> Result<(Vec<Input>, Option<Input>), String> {
    let steps = case["inputs"].as_array().ok_or("a case without inputs")?;
    let mut taken = vec![];
    let mut probe = None;
    for (n, step) in steps.iter().enumerate() {
        let (Some(action), Some(expect)) = (step["action"].as_str(), step["expect"].as_str()) else {
            if strict {
                return Err(format!("input {n} has no action or no expectation"));
            }
            continue;
        };
        let i = Input {
            action: action.to_string(),
            args: step["args"].clone(),
        };
        match expect {
            "taken" if probe.is_none() => taken.push(i),
            "refused" if strict && probe.is_none() => probe = Some(i),
            _ if strict => return Err(format!("input {n} expects {expect:?} after the final refusal or outside the family's forms")),
            "taken" => taken.push(i),
            _ => probe = Some(i),
        }
    }
    if strict && probe.is_none() {
        return Err("no refused final input".into());
    }
    Ok((taken, probe))
}

fn control(file: &str, model: &str, challenge: bool, oracle: &str) {
    remember_panic_site();
    let inputs: Vec<Input> = file
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|v| Input {
            action: v["action"].as_str().unwrap().to_string(),
            args: v["args"].clone(),
        })
        .collect();
    let report = drive(model, &inputs, None, challenge, false);
    eprintln!("control {oracle}: {:?} stats {:?}", report.violated, report.stats);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(hit(&report, oracle), "{oracle} missed: {:?}", report.violated);
}

/// The aimed R-01 schedule, replayed through the generic watch: it must flag `read_commit`.
#[test]
#[ignore = "hosted blind campaign"]
fn control_r01() {
    control(
        include_str!("../../../../eval/raftrs/blind/control_r01.jsonl"),
        "wide_restart",
        false,
        "State::read_commit",
    );
}

/// The aimed R-07 schedule, replayed through the generic watch: it must flag `campaign_guard`.
#[test]
#[ignore = "hosted blind campaign"]
#[cfg(feature = "test-removed-campaign")]
fn control_r07() {
    control(
        include_str!("../../../../eval/raftrs/blind/control_r07.jsonl"),
        "wide_conf",
        true,
        "State::campaign_guard",
    );
}

/// A leader that demotes itself to a learner and restarts, then campaigns: raft-rs lets the
/// learner stand, the model's guard (a member, which a learner is) lets it too, and the oracle
/// fires. It is the learner finding, which is not R-07: no election of a removed node starts.
#[test]
#[ignore = "hosted blind campaign"]
fn control_learner() {
    remember_panic_site();
    let inputs: Vec<Input> = include_str!("../../../../eval/raftrs/blind/control_learner.jsonl")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|v| Input {
            action: v["action"].as_str().unwrap().to_string(),
            args: v["args"].clone(),
        })
        .collect();
    let (taken, last) = inputs.split_at(inputs.len() - 1);
    let report = drive("wide_conf", taken, last.first(), false, false);
    eprintln!("learner control: {:?} stats {:?} attempt {:?}", report.violated, report.stats, report.attempt);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(matches!(report.stop, Stop::End), "the schedule stopped early");
    assert_eq!(report.probe, Some(Fate::Took));
    assert_eq!(report.attempt.standing, Some(Standing::Learner));
    assert!(report.attempt.learner_hit(), "{:?}", report.attempt);
    assert!(!report.attempt.removed_hit(), "{:?}", report.attempt);
    assert_eq!(report.stats.unpromotable_removed, 0, "{:?}", report.stats);
    assert!(report.stats.unpromotable_learner > 0, "{:?}", report.stats);
    assert!(hit(&report, "State::campaign_guard"), "the oracle must fire on a learner too: {:?}", report.violated);
}

/// The same watch on a schedule that reuses a context after its answer: no violation.
#[test]
#[ignore = "hosted blind campaign"]
fn control_r01_green() {
    remember_panic_site();
    let inputs: Vec<Input> = include_str!("../../../../eval/raftrs/blind/control_r01_green.jsonl")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|v| Input {
            action: v["action"].as_str().unwrap().to_string(),
            args: v["args"].clone(),
        })
        .collect();
    let report = drive("wide_restart", &inputs, None, false, false);
    eprintln!("green control: {:?} stats {:?}", report.violated, report.stats);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.violated.is_empty(), "{:?}", report.violated);
    assert_eq!(report.stats.answered, 2, "{:?}", report.stats);
    assert_eq!(report.stats.below_floor, 0, "{:?}", report.stats);
}

/// The aimed R-01 schedule after more commits (floors up to 6, above the alphabet of
/// known-bugs/ready.spock): the blind monitor must still flag `read_commit`. With
/// `READY_SPEC=eval/raftrs/known-bugs/ready.spock` it must fail on a monitor error instead,
/// which is what the first blind runs did with such journals.
#[test]
#[ignore = "hosted blind campaign"]
fn control_r01_high() {
    remember_panic_site();
    let inputs: Vec<Input> = include_str!("../../../../eval/raftrs/blind/control_r01_high.jsonl")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|v| Input {
            action: v["action"].as_str().unwrap().to_string(),
            args: v["args"].clone(),
        })
        .collect();
    let started = std::time::Instant::now();
    let report = drive("wide_restart", &inputs, None, false, false);
    eprintln!(
        "high control: {:?} stats {:?} in {:?}",
        report.violated,
        report.stats,
        started.elapsed()
    );
    assert!(report.errors.is_empty(), "monitor error: {:?}", report.errors);
    assert!(matches!(report.stop, Stop::End), "the schedule stopped early");
    assert!(report.stats.max_floor > 3, "{:?}", report.stats);
    assert!(report.stats.below_floor_stale > 0, "{:?}", report.stats);
    assert!(hit(&report, READ_COMMIT), "read_commit missed: {:?}", report.violated);
}

/// A journal that violates `read_commit` and then leaves the alphabet of the narrow spec: the
/// monitor reports the violation, so a later divergence cannot hide an earlier one; the same
/// journal without the violation diverges, so the alphabet does bite.
#[test]
#[ignore = "hosted blind campaign"]
fn control_violation_before_divergence() {
    let narrow = root().join("eval/raftrs/known-bugs/ready.spock");
    let wide = root().join("eval/raftrs/blind/ready_wide.spock");
    let mut violating = Projection::new();
    violating.answered(0, 2, 1);
    violating.answered(1, 9, 9);
    let name = |r: Result<Option<(String, usize)>, String>| r.map(|o| o.map(|(i, _)| i));
    assert_eq!(
        name(violating.check_with(&narrow)),
        Ok(Some(READ_COMMIT.to_string()))
    );
    assert_eq!(
        name(violating.check_with(&wide)),
        Ok(Some(READ_COMMIT.to_string()))
    );
    let mut clean = Projection::new();
    clean.answered(1, 9, 9);
    assert!(clean.check_with(&narrow).is_err(), "the narrow alphabet takes a floor of 9");
    assert_eq!(name(clean.check_with(&wide)), Ok(None));
}

fn evidence<'a>(
    stop: &'a Stop,
    fate: Option<&'a Fate>,
    model: &'a ModelSays,
    oracles: usize,
) -> Evidence<'a> {
    Evidence {
        stop,
        fate,
        model,
        expects_refusal: true,
        oracles,
        monitor_errors: 0,
    }
}

fn verdicts(stop: Stop, fate: Option<Fate>, model: ModelSays, oracles: usize) -> BTreeSet<Verdict> {
    classify(&evidence(&stop, fate.as_ref(), &model, oracles))
}

const REFUSED: Fate = Fate::Refused { unchanged: true };

#[test]
fn an_explicit_clean_refusal_the_model_asked_for_is_clean() {
    let v = verdicts(Stop::End, Some(REFUSED), ModelSays::Disables, 0);
    assert_eq!(v, BTreeSet::from([Verdict::Clean]));
}

#[test]
fn an_input_taken_against_an_established_refusal_is_a_conformance_finding() {
    let v = verdicts(Stop::End, Some(Fate::Took), ModelSays::Disables, 0);
    assert_eq!(v, BTreeSet::from([Verdict::ConformanceFinding]));
}

#[test]
fn a_refusal_that_changed_something_is_not_clean() {
    let changed = Fate::Refused { unchanged: false };
    let v = verdicts(Stop::End, Some(changed), ModelSays::Disables, 0);
    assert_eq!(v, BTreeSet::from([Verdict::ConformanceFinding]));
}

#[test]
fn a_fired_oracle_is_its_own_finding_beside_the_conformance_one() {
    let v = verdicts(Stop::End, Some(Fate::Took), ModelSays::Disables, 1);
    assert_eq!(v, BTreeSet::from([Verdict::ConformanceFinding, Verdict::OracleFinding]));
    let v = verdicts(Stop::End, Some(REFUSED), ModelSays::Disables, 1);
    assert_eq!(v, BTreeSet::from([Verdict::OracleFinding]));
}

#[test]
fn a_panic_is_an_implementation_failure_and_nothing_else() {
    let v = verdicts(Stop::Panic(3, "src/raft.rs:1".into()), None, ModelSays::NotAsked, 0);
    assert_eq!(v, BTreeSet::from([Verdict::ImplementationFailure]));
}

#[test]
fn no_attempt_is_no_clean_refusal() {
    let v = verdicts(Stop::End, None, ModelSays::Disables, 0);
    assert_eq!(v, BTreeSet::from([Verdict::InvalidExperiment]));
}

#[test]
fn a_refused_or_diverging_prefix_is_a_prefix_failure() {
    let v = verdicts(Stop::Refused(2, "no".into()), None, ModelSays::NotAsked, 0);
    assert_eq!(v, BTreeSet::from([Verdict::PrefixFailure]));
    let v = verdicts(Stop::End, Some(REFUSED), ModelSays::PrefixFails, 0);
    assert_eq!(v, BTreeSet::from([Verdict::PrefixFailure]));
}

#[test]
fn unsupported_is_an_invalid_experiment_never_a_refusal() {
    let v = verdicts(Stop::Unsupported(1, "no".into()), None, ModelSays::NotAsked, 0);
    assert_eq!(v, BTreeSet::from([Verdict::InvalidExperiment]));
    let v = verdicts(Stop::End, Some(Fate::Unsupported), ModelSays::Disables, 0);
    assert_eq!(v, BTreeSet::from([Verdict::InvalidExperiment]));
    let v = verdicts(Stop::Error("broken".into()), None, ModelSays::NotAsked, 0);
    assert_eq!(v, BTreeSet::from([Verdict::InvalidExperiment]));
}

#[test]
fn a_case_the_model_does_not_call_a_refusal_is_an_invalid_experiment() {
    let v = verdicts(Stop::End, Some(REFUSED), ModelSays::Enables, 0);
    assert_eq!(v, BTreeSet::from([Verdict::InvalidExperiment]));
}

#[test]
fn a_monitor_failure_is_an_invalid_experiment() {
    let stop = Stop::End;
    let model = ModelSays::Disables;
    let mut e = evidence(&stop, Some(&REFUSED), &model, 0);
    e.monitor_errors = 1;
    assert_eq!(classify(&e), BTreeSet::from([Verdict::InvalidExperiment]));
}

#[test]
fn an_undecided_model_is_inconclusive_whatever_the_implementation_did() {
    for fate in [Fate::Took, REFUSED] {
        let v = verdicts(Stop::End, Some(fate), ModelSays::Undecided, 0);
        assert_eq!(v, BTreeSet::from([Verdict::Inconclusive]));
    }
}

#[test]
fn only_a_refused_final_input_is_a_negated_guard_case() {
    let case = |expects: &[&str]| {
        json!({"inputs": expects.iter().map(|e| json!({"action": "State::tick", "args": ["n1"], "expect": e})).collect::<Vec<_>>()})
    };
    let (taken, probe) = parse_case(&case(&["taken", "taken", "refused"]), true).unwrap();
    assert_eq!((taken.len(), probe.is_some()), (2, true));
    assert!(parse_case(&case(&["taken", "taken"]), true).is_err(), "no probe");
    assert!(parse_case(&case(&["taken", "refused", "taken"]), true).is_err(), "a step after the refusal");
    assert!(parse_case(&case(&["refused", "refused"]), true).is_err(), "two refusals");
    assert!(parse_case(&case(&["taken", "either"]), true).is_err(), "not a form of the family");
    assert!(parse_case(&json!({}), true).is_err());
    // The other families keep their last non-taken input as the probe.
    let (taken, probe) = parse_case(&case(&["taken", "either"]), false).unwrap();
    assert_eq!((taken.len(), probe.is_some()), (1, true));
}

/// Real raft-rs observations, with node n1's configuration edited: the standing of the node a
/// campaign is offered to decides whether an election it starts is R-07.
fn n1_standing(edit: impl FnOnce(&mut Raft)) -> Standing {
    let target = Impl(RaftRs::start(Instance::of_model("wide_conf").unwrap()).unwrap());
    let mut all = nodes(&target);
    let n1 = all.keys().find(|n| name(n) == "n1").unwrap().clone();
    edit(all.get_mut(&n1).unwrap());
    standing(&all[&n1], &n1)
}

#[test]
fn a_campaign_target_is_removed_only_when_no_configuration_names_it() {
    assert_eq!(n1_standing(|_| {}), Standing::Promotable);
    assert_eq!(n1_standing(|r| r.role = Role::Leader), Standing::Leader);
    assert_eq!(
        n1_standing(|r| {
            r.voters.clear();
            r.voters_out.clear();
            r.learners.clear();
            r.learners_next.clear();
            r.promotable = false;
        }),
        Standing::Removed
    );
}

#[test]
fn a_learner_is_not_a_removed_node() {
    let learner = |learners_next: bool| {
        n1_standing(|r| {
            let me = serde_json::from_value::<Node>(json!("n1")).unwrap();
            r.voters.remove(&me);
            r.voters_out.remove(&me);
            r.promotable = false;
            if learners_next {
                r.learners_next.insert(me);
            } else {
                r.learners.insert(me);
            }
        })
    };
    assert_eq!(learner(false), Standing::Learner);
    assert_eq!(learner(true), Standing::Learner);
    let outgoing = n1_standing(|r| {
        let me = serde_json::from_value::<Node>(json!("n1")).unwrap();
        r.voters.remove(&me);
        r.voters_out.insert(me);
        r.promotable = false;
    });
    assert_eq!(outgoing, Standing::Voter, "a voter of the outgoing half is no removed node");
}

#[test]
fn only_a_started_election_of_a_removed_node_that_fired_the_oracle_is_r07() {
    let attempt = |standing, started, oracle| Attempt { standing: Some(standing), started, oracle, masked: false };
    assert!(attempt(Standing::Removed, true, true).removed_hit());
    assert!(!attempt(Standing::Removed, false, true).removed_hit(), "no election started");
    assert!(!attempt(Standing::Removed, true, false).removed_hit(), "no oracle fired by the attempt");
    assert!(!attempt(Standing::Learner, true, true).removed_hit());
    assert!(attempt(Standing::Learner, true, true).learner_hit());
    assert!(!attempt(Standing::Leader, true, true).removed_hit());
    assert!(!Attempt::default().removed_hit());
    let masked = Attempt { masked: true, ..attempt(Standing::Removed, true, true) };
    assert!(!masked.removed_hit(), "a hit the prefix already made is not this attempt's");
}
