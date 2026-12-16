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
    m.check(None);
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
