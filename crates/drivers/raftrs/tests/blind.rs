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

use common::{Impl, root};
use harness::{Applied, Input, Run, Target};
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
        std::io::Write::write_all(
            &mut child.stdin.take().unwrap(),
            self.run.jsonl().as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
            format!(
                "monitor report: {e}: {}",
                String::from_utf8_lossy(&out.stdout)
            )
        })?;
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
    serde_json::to_value(n)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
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
            .map(|(n, r)| {
                (
                    name(n),
                    json!({"role": r.role, "term": r.term, "commit": r.commit}),
                )
            })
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
            reads: start
                .keys()
                .map(|n| (n.clone(), Reads::default()))
                .collect(),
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
            if i.action == "State::read"
                && serde_json::from_value::<Node>(i.args[0].clone())
                    .ok()
                    .as_ref()
                    == Some(n)
            {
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
    /// The driver refused or could not take an input the model enabled.
    Refused(usize, String),
    /// raft-rs aborted inside the driver call: (step, panic site).
    Panic(usize, String),
    Error(String),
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
    /// The probe's fate in a witness: took or refused.
    probe: Option<bool>,
}

fn drive(model: &str, inputs: &[Input], probe: Option<&Input>, challenge: bool) -> Report {
    let instance = Instance::of_model(model).expect("an instance the driver runs");
    let mut target = Impl(RaftRs::start(instance).expect("start raft-rs"));
    #[cfg(feature = "test-removed-campaign")]
    {
        target.0.challenge_guard = challenge;
    }
    #[cfg(not(feature = "test-removed-campaign"))]
    assert!(
        !challenge,
        "the guard challenge needs --features test-removed-campaign"
    );
    let probing = std::env::var("RAFTRS_PROBE").as_deref() == Ok("1");
    let mut watch = Watch::new(&nodes(&target));
    let mut stop = Stop::End;
    let mut probe_took = None;
    for (k, i) in inputs.iter().chain(probe).enumerate() {
        let is_probe = k >= inputs.len();
        let before = nodes(&target);
        match catch_unwind(AssertUnwindSafe(|| target.apply(i))) {
            Ok(Ok(Applied::Took)) => {
                let after = nodes(&target);
                watch.took(i, &before, &after);
                if is_probe {
                    probe_took = Some(true);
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
            Ok(Ok(Applied::Refused(why) | Applied::Unsupported(why))) => {
                if is_probe {
                    probe_took = Some(false);
                } else {
                    stop = Stop::Refused(k, why);
                    break;
                }
            }
            Ok(Err(e)) => {
                stop = Stop::Error(format!("step {k}: {e:?}"));
                break;
            }
            Err(_) => {
                stop = Stop::Panic(k, PANIC_AT.lock().unwrap().clone());
                break;
            }
        }
    }
    let v = watch.verdicts();
    Report {
        stop,
        violated: v.violated,
        errors: v.errors,
        stats: v.stats,
        journals: v.journals,
        details: v.details,
        probe: probe_took,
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
        let report = drive(&model(), &inputs, None, challenge());
        let found = !report.violated.is_empty() || matches!(report.stop, Stop::Panic(..));
        if found {
            eprintln!(
                "walk {seed}: {} inputs, {:?}, stop {}, stats {:?}",
                inputs.len(),
                report.violated,
                match &report.stop {
                    Stop::Panic(k, at) => format!("panic at step {k} ({at})"),
                    Stop::Refused(k, why) => format!("refused at step {k}: {why}"),
                    Stop::Error(e) => e.clone(),
                    Stop::End => "end".into(),
                },
                report.stats
            );
            // Every R-01 hit is shown whole, with its read steps and the journal the monitor
            // read; other oracles show their first hit.
            let r01 = report
                .violated
                .iter()
                .any(|(oracle, _, _)| oracle == READ_COMMIT);
            let new_oracle = report.violated.iter().fold(false, |any, (oracle, _, _)| {
                shown.insert(oracle.clone()) || any
            });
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
                    eprintln!(
                        "HIT-JOURNAL walk {seed} {label} {}",
                        json!(jsonl.lines().collect::<Vec<_>>())
                    );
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
    tally.print(
        json!({"mode": "walks", "model": model(), "challenge": challenge(),
        "probe": std::env::var("RAFTRS_PROBE").unwrap_or_default(),
        "walks": walks, "seed0": first, "steps": steps,
        "args": std::env::var("SPOCK_WALK_ARGS").unwrap_or_default()}),
    );
    assert_eq!(
        tally.monitor_errors, 0,
        "journals the monitor could not check"
    );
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
        if case["drivable"] == false {
            undrivable += 1;
            continue;
        }
        let mut taken = vec![];
        let mut probe = None;
        for step in case["inputs"].as_array().unwrap() {
            let i = Input {
                action: step["action"].as_str().unwrap().to_string(),
                args: step["args"].clone(),
            };
            match step["expect"].as_str() {
                Some("taken") => taken.push(i),
                _ => probe = Some(i),
            }
        }
        let report = drive(&model(), &taken, probe.as_ref(), challenge());
        let family = case["family"].as_str().unwrap_or("?").to_string();
        let id = format!(
            "{}#{}",
            case["action"].as_str().unwrap_or("?"),
            case["goal"].as_str().unwrap_or("?")
        );
        if let (Some(p), Some(i)) = (report.probe, &probe) {
            *probes
                .entry(format!(
                    "{} {}",
                    i.action,
                    if p { "taken" } else { "refused" }
                ))
                .or_default() += 1;
        }
        if !report.violated.is_empty() || matches!(report.stop, Stop::Panic(..)) {
            eprintln!("case {id} ({family}): {:?}", report.violated);
        }
        families
            .entry(family)
            .or_default()
            .note(k as u64 + 1, &report);
    }
    for (family, tally) in &families {
        tally.print(json!({"mode": "cases", "family": family, "model": model(),
            "challenge": challenge(), "cases": files.len(), "undrivable": undrivable,
            "probes": probes}));
    }
    let unread: u64 = families.values().map(|t| t.monitor_errors).sum();
    assert_eq!(unread, 0, "journals the monitor could not check");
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
    let report = drive(model, &inputs, None, challenge);
    eprintln!(
        "control {oracle}: {:?} stats {:?}",
        report.violated, report.stats
    );
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(
        hit(&report, oracle),
        "{oracle} missed: {:?}",
        report.violated
    );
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
    let report = drive("wide_restart", &inputs, None, false);
    eprintln!(
        "green control: {:?} stats {:?}",
        report.violated, report.stats
    );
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
    let report = drive("wide_restart", &inputs, None, false);
    eprintln!(
        "high control: {:?} stats {:?} in {:?}",
        report.violated,
        report.stats,
        started.elapsed()
    );
    assert!(
        report.errors.is_empty(),
        "monitor error: {:?}",
        report.errors
    );
    assert!(
        matches!(report.stop, Stop::End),
        "the schedule stopped early"
    );
    assert!(report.stats.max_floor > 3, "{:?}", report.stats);
    assert!(report.stats.below_floor_stale > 0, "{:?}", report.stats);
    assert!(
        hit(&report, READ_COMMIT),
        "read_commit missed: {:?}",
        report.violated
    );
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
    assert!(
        clean.check_with(&narrow).is_err(),
        "the narrow alphabet takes a floor of 9"
    );
    assert_eq!(name(clean.check_with(&wide)), Ok(None));
}
