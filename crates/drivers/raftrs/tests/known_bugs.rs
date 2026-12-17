//! Aimed walks on the same driver, observations, effects and strict trace
//! oracle as replay.rs. Only inputs and message delivery order are chosen.
mod common;
#[path = "known_bugs/monitor.rs"]
mod monitor;
use monitor::Monitor;

use common::{Impl, root};
use harness::{Applied, Input, Run, Target, Verdict};
use raftrs_driver::{
    Instance, RaftRs,
    generated::{Driver, Node, Raft, Role},
};
use serde_json::{Value, json};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Stdio};

fn capture(name: &str, run: &Run) {
    if let Some(dir) = std::env::var_os("HISTORY_OUT") {
        let path = std::path::PathBuf::from(dir).join(format!("{name}.jsonl"));
        std::fs::write(path, run.jsonl()).unwrap();
    }
}

// One allocator across every node of one fresh driver. Zero encodes empty.
fn fresh(next: &mut u16) -> u8 {
    let id = u8::try_from(*next).expect("unique read contexts exhausted");
    *next += 1;
    id
}

#[test]
#[should_panic(expected = "unique read contexts exhausted")]
fn history_rejects_context_wraparound() {
    let mut next = 1;
    for id in 1..=255 {
        assert_eq!(fresh(&mut next), id);
    }
    fresh(&mut next);
}

#[test]
#[ignore = "hosted history replay"]
fn history_observations() {
    let unique = std::env::var_os("RAFTRS_UNIQUE_CTX").is_some();
    for name in ["control_r01", "control_r01_green", "control_r01_high"] {
        let mut w = Walk::new("wide_restart");
        let mut next = 1;
        let path = root()
            .join("eval/raftrs/blind")
            .join(format!("{name}.jsonl"));
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let row: Value = serde_json::from_str(line).unwrap();
            let mut args = row["args"].clone();
            let action = row["action"]
                .as_str()
                .unwrap()
                .strip_prefix("State::")
                .unwrap();
            if unique && action == "read" {
                args[1] = json!(fresh(&mut next));
            }
            w.act(action, args);
        }
        if unique {
            capture("unique", &w.run);
            break;
        }
        w.check();
        capture(name, &w.run);
    }
}

struct Walk {
    model: &'static str,
    driver: Impl,
    run: Run,
}

fn input(name: &str, args: Value) -> Input {
    Input {
        action: format!("State::{name}"),
        args,
    }
}

impl Walk {
    fn new(model: &'static str) -> Self {
        let driver = Impl(RaftRs::start(Instance::of_model(model).unwrap()).unwrap());
        let run = Run::new(&driver.observe().unwrap());
        Self { model, driver, run }
    }

    fn state(&self) -> Value {
        self.driver.observe().unwrap()
    }

    fn node(&self, name: &str) -> Raft {
        let n: Node = serde_json::from_value(json!(name)).unwrap();
        self.driver
            .0
            .observe()
            .unwrap()
            .node
            .unwrap()
            .0
            .remove(&n)
            .unwrap()
    }

    fn take(&mut self, i: Input) {
        eprintln!("step {} {} {}", self.run.len(), i.action, i.args);
        let result = self.driver.apply(&i).unwrap();
        assert!(matches!(result, Applied::Took), "{result:?}");
        self.run.step_ops(&i, &self.state(), self.driver.ops());
    }

    fn act(&mut self, name: &str, args: Value) {
        self.take(input(name, args));
    }

    fn message(&self, kind: &str, from: &str, to: &str, fields: Value) -> Input {
        let state = self.state();
        let net = state["net"].as_array().unwrap();
        let hits: Vec<_> = net
            .iter()
            .filter(|m| {
                m["kind"] == kind
                    && m["from"] == from
                    && m["to"] == to
                    && fields.as_object().unwrap().iter().all(|(k, v)| m[k] == *v)
            })
            .collect();
        let [message] = hits.as_slice() else {
            panic!("not unique: {kind} {from}->{to} {fields} in {net:?}");
        };
        input("deliver", json!([message]))
    }

    fn send(&mut self, kind: &str, from: &str, to: &str) {
        self.take(self.message(kind, from, to, json!({})));
    }

    fn append(&mut self, from: &str, to: &str, index: i64) {
        self.take(self.message("MsgAppend", from, to, json!({"index": index})));
    }

    fn ack(&mut self, from: &str, to: &str, index: i64) {
        self.take(self.message("MsgAppendResponse", from, to, json!({"index": index})));
    }

    fn elect(&mut self, n: &str, via: &str) {
        self.act("campaign", json!([n]));
        for (vote, reply) in [
            ("MsgRequestPreVote", "MsgRequestPreVoteResponse"),
            ("MsgRequestVote", "MsgRequestVoteResponse"),
        ] {
            self.send(vote, n, via);
            self.send(reply, via, n);
        }
        assert_eq!(self.node(n).role, Role::Leader);
    }

    fn establish(&mut self) {
        self.elect("n1", "n2");
        for n in ["n2", "n3"] {
            self.append("n1", n, 0);
            self.ack(n, "n1", 1);
        }
        assert_eq!(self.node("n1").commit, 1);
    }

    fn remove_leader(&mut self) {
        self.act("propose_cc", json!(["n1", {"Simple":{"Remove":"n1"}}]));
        for n in ["n2", "n3"] {
            self.take(self.message(
                "MsgAppend",
                "n1",
                n,
                json!({"entries":[{"term":1,"data":{"Conf":{"Simple":{"Remove":"n1"}}}}]}),
            ));
        }
    }

    fn check(&self) {
        let spec = root().join("specs/raftrs/raftrs.spock");
        let verdict = harness::check(&spec, self.model, &self.run).unwrap();
        eprintln!(
            "{} strict {} steps: {verdict}",
            self.model,
            self.run.steps()
        );
        assert_eq!(verdict, Verdict::Pass);
    }

    // Verify every observation strictly before asking a separate, input-only
    // enabledness question at the panic/refusal (harness/session.rs).
    fn terminal(&self, i: &Input, enabled: bool) {
        self.check();
        let mut query = self.run.clone();
        query.step(i, &json!({}));
        let mut child = Command::new(harness::spock())
            .args(["trace", "--json", "--model", self.model])
            .arg(root().join("specs/raftrs/raftrs.spock"))
            .arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(query.jsonl().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        let outcome = &report["outcome"];
        eprintln!(
            "terminal step {} {} {}: {outcome}",
            self.run.len(),
            i.action,
            i.args
        );
        if enabled {
            assert_eq!(outcome["kind"], "matches");
            assert!(out.status.success());
        } else {
            assert_eq!(outcome["kind"], "diverges");
            assert_eq!(outcome["line"], query.len());
        }
    }

    fn abort(&mut self, i: Input, reason: &str) {
        self.terminal(&i, true);
        self.expect_panic(i, reason);
    }

    fn expect_panic(&mut self, i: Input, reason: &str) {
        let err =
            catch_unwind(AssertUnwindSafe(|| self.driver.apply(&i))).expect_err("missing panic");
        let text = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap();
        assert!(text.contains(reason), "unexpected panic: {text}");
        eprintln!("detected panic at step {}: {text}", self.run.len());
    }
}

#[test]
#[ignore = "hosted known-bug campaign"]
fn r01_delayed_echo() {
    let mut w = Walk::new("wide_restart");
    w.establish();
    let mut m = Monitor::new(false);
    m.read(&mut w, 1);
    for n in ["n2", "n3"] {
        w.send("MsgHeartbeat", "n1", n);
    }
    w.send("MsgHeartbeatResponse", "n2", "n1");
    assert_eq!(json!(w.node("n1").reads), json!([{"index":1,"ctx":1}]));
    m.ready(&w);
    m.check(None);
    // Keep n1 alive and isolated. Let n3's leader lease expire.
    for _ in 0..3 {
        w.act("tick", json!(["n3"]));
    }
    w.elect("n2", "n3");
    w.append("n2", "n3", 1);
    w.ack("n3", "n2", 2);
    w.act("propose", json!(["n2"]));
    w.take(w.message(
        "MsgAppend",
        "n2",
        "n3",
        json!({"index":2,"entries":[{"term":2,"data":"Prop"}]}),
    ));
    w.ack("n3", "n2", 3);
    w.append("n2", "n3", 3);
    for n in ["n2", "n3"] {
        assert_eq!(w.node(n).commit, 3);
    }
    let delayed = w.message("MsgHeartbeatResponse", "n3", "n1", json!({"ctx":1}));
    m.read(&mut w, 2);
    m.read(&mut w, 1);
    m.check(None);
    w.take(delayed);
    let reads = json!(w.node("n1").reads);
    assert_eq!(
        reads,
        json!([{"ctx":1,"index":1},{"ctx":2,"index":1},{"ctx":1,"index":1}])
    );
    eprintln!("R-01: quorum commit 3, old leader reads {reads}");
    w.check();
    m.ready(&w);
    capture("aimed", &w.run);
    // X answered at floor 1, then Y and a new X at floor 3.
    m.check(Some(("read_commit", 5)));
}

#[test]
#[ignore = "hosted known-bug campaign"]
fn r01_reuse_after_completion() {
    let mut w = Walk::new("wide_restart");
    let mut m = Monitor::new(false);
    w.establish();
    for _ in 0..2 {
        m.read(&mut w, 1);
        w.send("MsgHeartbeat", "n1", "n2");
        w.send("MsgHeartbeatResponse", "n2", "n1");
        m.ready(&w);
    }
    w.check();
    capture("completed", &w.run);
    m.check(None);
}

/// R-03: a MsgReadIndex with no entry stepped at a leader that has committed in its term. The
/// model drops it, as raft-rs does for a leader that has not (raft.rs, "invalid format of
/// MsgReadIndex"). Red: the vendored build indexes `entries[0]` and aborts. Green: with
/// `test-drop-empty-read-index` the committed arm drops it too and the strict trace passes.
/// Both need `wide_local`, so they are behind `test-local-msg`: the jobs that run this file with
/// the legacy model (which has no such model) leave them out.
#[test]
#[ignore = "hosted known-bug campaign"]
#[cfg(feature = "test-local-msg")]
fn r03_empty_read_index_after_current_term_commit() {
    let fixed = cfg!(feature = "test-drop-empty-read-index");
    let mut w = Walk::new("wide_local");
    w.elect("n1", "n2");
    // Before the leader's first commit the same input is dropped on both builds.
    w.act("read_entries", json!(["n1", 0, 0]));
    w.check();
    for n in ["n2", "n3"] {
        w.append("n1", n, 0);
        w.ack(n, "n1", 1);
    }
    assert_eq!(w.node("n1").commit, 1);
    let before = w.state();
    let bare = input("read_entries", json!(["n1", 0, 0]));
    if fixed {
        w.take(bare);
        w.check();
        assert_eq!(w.state(), before, "a dropped read changes nothing");
    } else {
        w.abort(bare, "index out of bounds");
    }
}

/// The second known-bug abort of `wide_local`: a MsgPropose with no entry stepped at a leader.
/// The model rejects it with no effect, whatever the leader's state. Red: the vendored build
/// reaches `fatal!("stepped empty MsgProp")`. Green: with `test-drop-empty-propose` it drops it.
#[test]
#[ignore = "hosted known-bug campaign"]
#[cfg(feature = "test-local-msg")]
fn empty_proposal_at_a_leader() {
    let fixed = cfg!(feature = "test-drop-empty-propose");
    let mut w = Walk::new("wide_local");
    w.establish();
    let before = w.state();
    let empty = input("propose_entries", json!(["n1", 0]));
    if fixed {
        w.take(empty);
        w.check();
        assert_eq!(w.state(), before, "a rejected proposal changes nothing");
    } else {
        w.abort(empty, "stepped empty MsgProp");
    }
}

/// The widened inputs next to R-03: the arities raft-rs serves or refuses by its own contract.
#[test]
#[ignore = "hosted known-bug campaign"]
#[cfg(feature = "test-local-msg")]
fn r03_controls_for_the_widened_inputs() {
    let mut w = Walk::new("wide_local");
    w.establish();
    // Two entries: served as the first entry's context, as `read` with it.
    w.act("read_entries", json!(["n1", 2, 1]));
    assert_eq!(json!(w.node("n1").read_queue.len()), json!(1));
    w.check();
    // One entry is RawNode::read_index.
    w.act("read_entries", json!(["n1", 1, 2]));
    assert_eq!(json!(w.node("n1").read_queue.len()), json!(2));
    w.check();
    // Two plain entries append at once, and k = 1 is `propose`.
    let log = w.node("n1").log.len();
    w.act("propose_entries", json!(["n1", 2]));
    assert_eq!(w.node("n1").log.len(), log + 2);
    w.act("propose_entries", json!(["n1", 1]));
    assert_eq!(w.node("n1").log.len(), log + 3);
    w.check();
    // Neither input is offered off a leader.
    for i in [
        input("read_entries", json!(["n2", 0, 0])),
        input("propose_entries", json!(["n2", 2])),
    ] {
        w.terminal(&i, false);
        assert!(matches!(w.driver.apply(&i).unwrap(), Applied::Refused(_)));
    }
}

#[test]
#[ignore = "hosted known-bug campaign"]
fn r04_prevote() {
    let seeded = cfg!(feature = "test-issue-511");
    // A granted pre-vote carries term 1 and survives both handlers.
    let mut control = Walk::new("wide_restart");
    control.act("campaign", json!(["n1"]));
    control.send("MsgRequestPreVote", "n1", "n2");
    control.message(
        "MsgRequestPreVoteResponse",
        "n2",
        "n1",
        json!({"term":1,"reject":false}),
    );
    control.check();
    let mut normal = Monitor::new(seeded);
    normal.respond(1, false, true);
    normal.check(None);

    let mut w = Walk::new("wide_restart");
    w.act("campaign", json!(["n3"]));
    let vote = w.message("MsgRequestPreVote", "n3", "n1", json!({"term":1}));
    let receiver = w.node("n1");
    assert_eq!(receiver.term, 0);
    assert!(receiver.priority > w.node("n3").priority);
    let mut m = Monitor::new(seeded);
    if seeded {
        w.abort(
            vote,
            "term should be set when sending MsgRequestPreVoteResponse",
        );
        // Failed send at the pre-Ready boundary. No emitted message.
        m.respond(receiver.term, true, false);
        m.check(Some(("send_defined", 1)));
    } else {
        w.take(vote);
        w.message(
            "MsgRequestPreVoteResponse",
            "n1",
            "n3",
            json!({"term":0,"reject":true}),
        );
        w.check();
        m.respond(receiver.term, true, true);
        m.check(None);
    }
}

#[test]
#[ignore = "hosted known-bug campaign"]
fn r05_removed_leader() {
    let mut w = Walk::new("wide_conf");
    w.establish();
    w.remove_leader();
    w.act("propose", json!(["n1"]));
    for n in ["n2", "n3"] {
        w.append("n1", n, 2);
    }
    for n in ["n2", "n3"] {
        w.ack(n, "n1", 2);
    }
    assert_eq!(json!(w.node("n1").voters), json!(["n2", "n3"]));
    w.ack("n2", "n1", 3);
    w.abort(
        w.message("MsgAppendResponse", "n3", "n1", json!({"index":3})),
        "None",
    );
}

#[test]
#[ignore = "hosted known-bug campaign"]
#[cfg(feature = "test-removed-campaign")]
fn r07_removed_campaign() {
    let mut control = Walk::new("wide_conf");
    let before = control.node("n1");
    control.act("campaign", json!(["n1"]));
    control.check();
    let mut normal = Monitor::new(false);
    normal.attempt(
        before.promotable,
        control.node("n1").role == Role::PreCandidate,
    );
    normal.check(None);

    let mut w = Walk::new("wide_conf");
    w.establish();
    w.remove_leader();
    w.ack("n2", "n1", 2);
    w.act("restart", json!(["n1"]));
    assert_eq!(json!(w.node("n1").voters), json!(["n2", "n3"]));
    let campaign = input("campaign", json!(["n1"]));
    w.terminal(&campaign, false);
    let Applied::Refused(reason) = w.driver.apply(&campaign).unwrap() else {
        panic!("missing guard")
    };
    assert!(reason.contains("no member"));
    eprintln!("R-07: {reason}");
    let removed = w.node("n1");
    assert_eq!(removed.role, Role::Follower);
    assert!(!removed.promotable);
    w.driver.0.challenge_guard = true;
    w.take(campaign);
    let mut m = Monitor::new(false);
    let after = w.node("n1");
    assert_eq!(after.role, Role::PreCandidate);
    m.attempt(removed.promotable, after.role == Role::PreCandidate);
    m.check(Some(("campaign_guard", 1)));

    // Beyond the first violation this is a driver-only confirmation.
    // Clear the voters' leases, then deliver only the new term's votes.
    for peer in ["n2", "n3"] {
        w.act("restart", json!([peer]));
    }
    for (vote, reply) in [
        ("MsgRequestPreVote", "MsgRequestPreVoteResponse"),
        ("MsgRequestVote", "MsgRequestVoteResponse"),
    ] {
        for peer in ["n2", "n3"] {
            w.take(w.message(vote, "n1", peer, json!({"term":2})));
            let response = w.message(reply, peer, "n1", json!({"term":2,"reject":false}));
            if vote == "MsgRequestVote" && peer == "n3" {
                assert_eq!(w.node("n1").role, Role::Candidate);
                w.expect_panic(response, "None");
                return;
            }
            w.take(response);
        }
    }
    panic!("missing winning vote");
}

/// Issue 60, gating. In the state R-07 starts from (n1 led, removed itself, applied its removal
/// and restarted as a follower outside the configuration), the model of `wide_removed` says a
/// correct node ignores MsgHup, so the strict check of raft-rs's campaign must fail on the
/// campaign. A driver that ignores it instead (or a model that stops saying so) turns this red.
#[test]
fn removed_node_campaign_diverges_from_the_model() {
    let mut w = Walk::new("wide_removed");
    w.establish();
    w.remove_leader();
    w.ack("n2", "n1", 2);
    w.act("restart", json!(["n1"]));
    assert_eq!(json!(w.node("n1").voters), json!(["n2", "n3"]));
    assert_eq!(w.node("n1").role, Role::Follower);
    assert!(!w.node("n1").promotable);
    // The model has the step (ignoring), and `campaign`, with its member guard, does not.
    w.terminal(&input("campaign_removed", json!(["n1"])), true);
    w.terminal(&input("campaign", json!(["n1"])), false);
    w.act("campaign_removed", json!(["n1"]));
    assert_eq!(w.node("n1").role, Role::PreCandidate);
    let spec = root().join("specs/raftrs/raftrs.spock");
    match harness::check(&spec, "wide_removed", &w.run).unwrap() {
        Verdict::Fail(_) => {}
        other => panic!("raft-rs's campaign by a removed node conforms: {other}"),
    }
}

/// Issue 60, gating. A leader that applied its own removal stays leader and drops a proposal
/// (ProposalDropped), which the model takes as nothing changed: the driver reports it taken and
/// the strict check passes.
#[test]
fn removed_leader_drops_a_proposal_as_the_model_says() {
    let mut w = Walk::new("wide_removed");
    w.establish();
    w.remove_leader();
    w.ack("n2", "n1", 2);
    assert_eq!(json!(w.node("n1").voters), json!(["n2", "n3"]));
    assert_eq!(w.node("n1").role, Role::Leader);
    let before = w.node("n1").log;
    w.terminal(&input("propose_removed", json!(["n1"])), true);
    w.act("propose_removed", json!(["n1"]));
    assert_eq!(w.node("n1").log, before);
    w.check();
}

/// R-02 up to the crash: a leader that applies before it persists (`set_apply_limit`) commits
/// 2 and then 3 with its followers' acks, applies 3, and crashes with its durable cut and
/// every cached write but the last (the one that stored commit 3). It restarts with log 1..=3,
/// stored commit 2 and applied 3.
///
/// The application here keeps `applied` (and the ConfStates of what it applied, which the
/// driver assumes are durable together with it) at once, while its raft writes wait for
/// `persist`. vendor/raft-rs/src/lib.rs:304-309 documents that raft-rs does not persist the
/// commit index before entries are applied, and tells the application to persist the commit
/// with what it applies, or to clamp the commit to max(commit, applied) after a restart. This
/// application does neither, so R-02 is a contract hazard of that documented misuse, not an
/// undocumented vendor bug.
fn r02_schedule() -> Walk {
    let mut w = Walk::new("wide_persist");
    // Messages of a node that does not lead wait for its `persist`.
    w.act("campaign", json!(["n1"]));
    w.act("persist", json!(["n1"]));
    w.send("MsgRequestPreVote", "n1", "n2");
    w.act("persist", json!(["n2"]));
    w.send("MsgRequestPreVoteResponse", "n2", "n1");
    w.act("persist", json!(["n1"]));
    w.send("MsgRequestVote", "n1", "n2");
    w.act("persist", json!(["n2"]));
    w.send("MsgRequestVoteResponse", "n2", "n1");
    assert_eq!(w.node("n1").role, Role::Leader);
    w.act("set_apply_limit", json!(["n1", 2]));
    for n in ["n2", "n3"] {
        w.append("n1", n, 0);
        w.act("persist", json!([n]));
        w.ack(n, "n1", 1);
    }
    w.act("persist", json!(["n1"]));
    assert_eq!(w.node("n1").commit, 1);
    w.act("propose", json!(["n1"]));
    w.act("propose", json!(["n1"]));
    for n in ["n2", "n3"] {
        for index in [1, 2] {
            let prop = json!({"index": index, "entries": [{"term": 1, "data": "Prop"}]});
            w.take(w.message("MsgAppend", "n1", n, prop));
        }
        w.act("persist", json!([n]));
        w.ack(n, "n1", 2);
        w.ack(n, "n1", 3);
    }
    let leader = w.node("n1");
    assert_eq!((leader.commit, leader.applied, leader.persisted), (3, 3, 1));
    w
}

/// The writes n1 cached since its last persist, as the model's `Disk` shows them.
fn cached(w: &Walk) -> Vec<Value> {
    let state = w.state();
    let disk = state["disk"].as_array().unwrap();
    let [_, d] = disk
        .iter()
        .find(|kv| kv[0] == "n1")
        .unwrap()
        .as_array()
        .unwrap()
        .as_slice()
    else {
        panic!("a disk entry is [node, disk]")
    };
    d["cache"].as_array().unwrap().clone()
}

#[test]
#[ignore = "hosted known-bug campaign"]
fn r02_crash_with_applied_above_stored_commit() {
    let mut w = r02_schedule();
    let cache = cached(&w);
    let k = cache.len() - 1;
    // The last write is the one that stored commit 3; the one before it stored commit 2.
    assert_eq!(cache[k]["commit"], 3);
    assert_eq!(cache[k - 1]["commit"], 2);
    assert_eq!(cache[k - 1]["log"].as_array().unwrap().len(), 3);
    w.act("crash", json!(["n1", k]));
    let n1 = w.node("n1");
    assert_eq!((n1.commit, n1.applied, n1.log.len()), (2, 3, 3));
    eprintln!("R-02: n1 restarted with stored commit 2 and applied 3");
    // The model's node waits for its commit to reach its applied index (a model choice, not
    // what lib.rs:304-309 prescribes); raft-rs aborts on the first Ready it advances.
    w.abort(
        input("campaign", json!(["n1"])),
        "applied(3) is out of range [prev_applied(3), committed(2)]",
    );
}

/// R-02's green control: the same schedule, but the crash keeps every write (`restart`), so
/// the stored commit is 3 and raft-rs conforms through the next campaign.
#[test]
#[ignore = "hosted known-bug campaign"]
fn r02_control_every_write_kept() {
    let mut w = r02_schedule();
    w.act("restart", json!(["n1"]));
    let n1 = w.node("n1");
    assert_eq!((n1.commit, n1.applied), (3, 3));
    w.act("campaign", json!(["n1"]));
    w.check();
}

/// Crash-free, and no R-02: after r02_schedule the leader has applied 3 with persisted 1 and a
/// limit of 2. Lowering the limit to 0 leaves raft-rs's applied index at 3: only the
/// application moves it, and RaftLog::applied_to refuses to move it back (raft_log.rs:322-336).
/// Before issue 56 the model's `after()` set applied to `top` (persisted + limit = 1), which
/// rolled it back to 1 and diverged here.
#[test]
#[ignore = "hosted known-bug campaign"]
fn r02_lowered_limit_keeps_applied() {
    let mut w = r02_schedule();
    w.act("set_apply_limit", json!(["n1", 0]));
    w.act("propose", json!(["n1"]));
    let n1 = w.node("n1");
    assert_eq!((n1.applied, n1.persisted, n1.apply_limit), (3, 1, 0));
    w.check();
}
