//! The read freshness oracle (R-01) on `wide_read`: every ReadState must reach the highest
//! commit of any node when its request was made (Raft thesis 6.4; the `read_index` doc).
//!
//! The ledger below is a second implementation of the model's `read_commit` over what the
//! driver observes (`asks` and `reads`), so the walks can be checked without a trace per step.
//! Its violations are split as the model splits them: `read_commit_unique` means the stale
//! answer's own context was requested once (collateral of a reused context in the R-01
//! schedule, so not yet a defect), and `read_commit` alone means a reused context was the stale
//! one: R-01, a hazard of that caller. A stale answer is a defect only if the walk reused no
//! context anywhere (`is_defect`), which is what the walks and the hosted gate fail on.
//!
//! The aimed tests and the walks need `spock` on the PATH or `$SPOCK_BIN` (the walks only to
//! generate inputs); the pure driver tests (`pins_*`) do not.
mod common;

use common::{Impl, root};
use harness::{Applied, Input, Kind, Run, Target, Verdict};
use raftrs_driver::{
    Instance, RaftRs,
    generated::{Ask, Driver, Node, Observation, Role},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

const MODEL: &str = "wide_read";

fn input(name: &str, args: Value) -> Input {
    Input {
        action: format!("State::{name}"),
        args,
    }
}

/// A ReadState below the floor of the request it answers.
#[derive(Debug, PartialEq, Eq)]
struct Stale {
    node: Node,
    position: usize,
    ctx: i64,
    index: i64,
    floor: i64,
    /// Whether its context was requested once, at any node, since the start: a caller that
    /// follows the unique id rule cannot have mistaken it for another request's answer, so this
    /// is a defect and not the reused-context hazard.
    unique: bool,
}

/// What the ledger found.
#[derive(Debug, Default, PartialEq, Eq)]
struct Findings {
    /// Requests the node accepted.
    requests: usize,
    /// ReadStates matched to a request.
    answered: usize,
    /// ... whose request had a floor above 1 (a stale answer was possible).
    answered_above_one: usize,
    /// ReadStates below the floor of the request they answer.
    stale: Vec<Stale>,
    /// Whether any context is requested twice, at any node, since the start.
    reused: bool,
}

/// The model's `answers_reach_floor`: the ReadState at position j answers the oldest live
/// request with its context made before it (`seen <= j`), and must reach that request's floor.
fn ledger(obs: &Observation) -> Findings {
    let mut f = Findings::default();
    let (Some(asks), Some(nodes)) = (&obs.asks, &obs.node) else {
        return f;
    };
    let mut uses: BTreeMap<i64, usize> = BTreeMap::new();
    for mine in asks.0.values() {
        for a in mine {
            *uses.entry(a.ctx).or_default() += 1;
        }
    }
    for (n, mine) in &asks.0 {
        f.requests += mine.len();
        let mut pending: Vec<Ask> = mine.clone();
        for (j, rs) in nodes.0[n].reads.iter().enumerate() {
            let Some(at) = pending
                .iter()
                .position(|a| a.live && a.ctx == rs.ctx && a.seen <= j as i64)
            else {
                continue;
            };
            let ask = pending.remove(at);
            f.answered += 1;
            f.answered_above_one += (ask.floor > 1) as usize;
            if rs.index < ask.floor {
                f.stale.push(Stale {
                    node: n.clone(),
                    position: j,
                    ctx: rs.ctx,
                    index: rs.index,
                    floor: ask.floor,
                    unique: uses[&rs.ctx] == 1,
                });
            }
        }
    }
    f.reused = uses.values().any(|&k| k > 1);
    f
}

/// A stale answer of a context requested once, in a walk that reused no context anywhere:
/// nothing it could be collateral of, so a stale read for a caller that followed the contract.
fn is_defect(f: &Findings) -> bool {
    f.stale.iter().any(|s| s.unique) && !f.reused
}

struct Walk {
    driver: Impl,
    run: Run,
}

impl Walk {
    fn new() -> Self {
        let driver = Impl(RaftRs::start(Instance::of_model(MODEL).unwrap()).unwrap());
        let run = Run::new(&driver.observe().unwrap());
        Self { driver, run }
    }

    fn observation(&self) -> Observation {
        self.driver.0.observe().unwrap()
    }

    fn reads(&self, n: &str) -> Value {
        let n: Node = serde_json::from_value(json!(n)).unwrap();
        json!(self.observation().node.unwrap().0[&n].reads)
    }

    fn take(&mut self, i: Input) {
        let result = self.driver.apply(&i).unwrap();
        assert!(matches!(result, Applied::Took), "{i:?}: {result:?}");
        self.run
            .step_ops(&i, &self.driver.observe().unwrap(), self.driver.ops());
    }

    fn act(&mut self, name: &str, args: Value) {
        self.take(input(name, args));
    }

    /// The one message of that kind, route and fields in the network, as a delivery: the network
    /// hands a heartbeat response that acknowledges a read over as `deliver_echo`.
    fn message(&self, kind: &str, from: &str, to: &str, fields: Value) -> Input {
        let state = self.driver.observe().unwrap();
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
        let [m] = hits.as_slice() else {
            panic!("not unique: {kind} {from}->{to} {fields} in {net:?}");
        };
        let echo = kind == "MsgHeartbeatResponse" && m["ctx"] != 0;
        input(if echo { "deliver_echo" } else { "deliver" }, json!([m]))
    }

    fn send(&mut self, kind: &str, from: &str, to: &str, fields: Value) {
        self.take(self.message(kind, from, to, fields));
    }

    fn append(&mut self, from: &str, to: &str, index: i64) {
        self.send("MsgAppend", from, to, json!({"index": index}));
    }

    fn ack(&mut self, from: &str, to: &str, index: i64) {
        self.send("MsgAppendResponse", from, to, json!({"index": index}));
    }

    fn elect(&mut self, n: &str, via: &str) {
        self.act("campaign", json!([n]));
        for (vote, reply) in [
            ("MsgRequestPreVote", "MsgRequestPreVoteResponse"),
            ("MsgRequestVote", "MsgRequestVoteResponse"),
        ] {
            self.send(vote, n, via, json!({}));
            self.send(reply, via, n, json!({}));
        }
        let n: Node = serde_json::from_value(json!(n)).unwrap();
        assert_eq!(self.observation().node.unwrap().0[&n].role, Role::Leader);
    }

    fn establish(&mut self) {
        self.elect("n1", "n2");
        for n in ["n2", "n3"] {
            self.append("n1", n, 0);
            self.ack(n, "n1", 1);
        }
    }

    fn read(&mut self, n: &str, ctx: i64) {
        self.act("read", json!([n, ctx]));
    }

    /// The 25-input shape: read X, hold one echo, depose the leader without ticking it, read Y,
    /// then `retry` (X again, or a fresh Z), deliver the echo. Returns the shape's walk.
    fn deposed_leader(retry: i64) -> Self {
        Self::deposed(true, retry)
    }

    /// The same shape with or without the read of Y in between.
    fn deposed(with_y: bool, retry: i64) -> Self {
        let mut w = Self::new();
        w.establish();
        w.read("n1", 1);
        for n in ["n2", "n3"] {
            w.send("MsgHeartbeat", "n1", n, json!({}));
        }
        w.send("MsgHeartbeatResponse", "n2", "n1", json!({}));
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
        if with_y {
            w.read("n1", 2);
        }
        w.read("n1", retry);
        w.send("MsgHeartbeatResponse", "n3", "n1", json!({"ctx":1}));
        w
    }

    fn check(&self) -> Verdict {
        let spec = root().join("specs/raftrs/raftrs.spock");
        let verdict = harness::check(&spec, MODEL, &self.run).unwrap();
        eprintln!("{MODEL} strict {} steps: {verdict}", self.run.steps());
        verdict
    }
}

static PANIC_AT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Records the raft-rs line of the last panic, which is how a known-bug abort is told apart.
fn remember_panic_site() {
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        if let Ok(mut site) = PANIC_AT.lock() {
            *site = at;
        }
    }));
}

fn violated(v: &Verdict) -> Option<&str> {
    match v {
        Verdict::Fail(f) => match &f.kind {
            Kind::Violated(name) => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// The driver on the pinned raft-rs gives the old leader's reads at index 1 with the quorum at
/// commit 3: the ledger finds the two answers below the floor, and only a reused context did it.
#[test]
fn pins_r01_stale_answers_at_a_deposed_leader() {
    let w = Walk::deposed_leader(1);
    assert_eq!(
        w.reads("n1"),
        json!([{"ctx":1,"index":1},{"ctx":2,"index":1},{"ctx":1,"index":1}])
    );
    let f = ledger(&w.observation());
    assert_eq!(f.requests, 3, "{f:?}");
    assert_eq!(f.answered, 3, "{f:?}");
    assert_eq!(f.answered_above_one, 2, "{f:?}");
    assert_eq!(f.stale.len(), 2, "{f:?}");
    assert!(f.reused, "{f:?}");
    // Y (context 2, requested once) is stale only as collateral of X's reuse: the echo of X
    // releases every request queued before the second X.
    let unique: Vec<_> = f.stale.iter().map(|s| (s.ctx, s.unique)).collect();
    assert_eq!(unique, [(2, true), (1, false)], "{f:?}");
}

/// Control of the defect path, with no spock: an answered request of a context used once, no
/// reuse anywhere, and the record's floor raised above the answer (a hand-built observation, as
/// if raft-rs had answered it stale) is a defect; the same with a reused context is not.
#[test]
fn a_stale_answer_with_no_reuse_is_a_defect() {
    let mut w = Walk::new();
    w.establish();
    w.read("n1", 1);
    w.send("MsgHeartbeat", "n1", "n2", json!({}));
    w.send("MsgHeartbeatResponse", "n2", "n1", json!({}));
    let mut obs = w.observation();
    let clean = ledger(&obs);
    assert_eq!(
        (clean.answered, clean.stale.len(), is_defect(&clean)),
        (1, 0, false)
    );
    let n1: Node = serde_json::from_value(json!("n1")).unwrap();
    obs.asks.as_mut().unwrap().0.get_mut(&n1).unwrap()[0].floor = 5;
    let f = ledger(&obs);
    assert_eq!(f.stale.len(), 1, "{f:?}");
    assert!(f.stale[0].unique && !f.reused && is_defect(&f), "{f:?}");
    // The same stale answer beside a second request of the context is the hazard, not a defect.
    let again = obs.asks.as_ref().unwrap().0[&n1][0].clone();
    obs.asks
        .as_mut()
        .unwrap()
        .0
        .get_mut(&n1)
        .unwrap()
        .push(again);
    let g = ledger(&obs);
    assert!(g.reused && !is_defect(&g), "{g:?}");
}

/// Without Y, the only stale answer is the reused context's own.
#[test]
fn pins_reuse_alone_is_stale_for_the_reused_context_only() {
    let w = Walk::deposed(false, 1);
    assert_eq!(
        w.reads("n1"),
        json!([{"ctx":1,"index":1},{"ctx":1,"index":1}])
    );
    let f = ledger(&w.observation());
    let unique: Vec<_> = f.stale.iter().map(|s| (s.ctx, s.unique)).collect();
    assert_eq!(unique, [(1, false)], "{f:?}");
}

/// A caller that retries under a fresh context gets no answer from the stale echo: the echo
/// carries context 1 and nothing is waiting for it, so Y and Z stay pending.
#[test]
fn pins_fresh_context_stays_pending() {
    let w = Walk::deposed_leader(3);
    assert_eq!(w.reads("n1"), json!([{"ctx":1,"index":1}]));
    let f = ledger(&w.observation());
    assert_eq!(f.requests, 3, "{f:?}");
    assert!(f.stale.is_empty() && !f.reused, "{f:?}");
}

/// Reusing a context after its read completed, with no echo held, is fine: every answer is
/// fresh.
#[test]
fn pins_reuse_after_completion_is_fresh() {
    let mut w = Walk::new();
    w.establish();
    for _ in 0..2 {
        w.read("n1", 1);
        w.send("MsgHeartbeat", "n1", "n2", json!({}));
        w.send("MsgHeartbeatResponse", "n2", "n1", json!({}));
    }
    assert_eq!(
        w.reads("n1"),
        json!([{"ctx":1,"index":1},{"ctx":1,"index":1}])
    );
    let f = ledger(&w.observation());
    assert_eq!(f.answered, 2, "{f:?}");
    assert!(f.stale.is_empty() && f.reused, "{f:?}");
}

/// Red: the model's invariant fails on the R-01 schedule. Y's context is requested once, so
/// `read_commit_unique` (listed first) reports it, as collateral of X's reuse; this also pins
/// the order of the two invariants.
#[test]
#[ignore = "needs spock"]
#[cfg(not(feature = "test-drop-stale-echo"))]
fn r01_is_red_for_the_unique_context_invariant_through_y() {
    let verdict = Walk::deposed_leader(1).check();
    assert_eq!(
        violated(&verdict),
        Some("State::read_commit_unique"),
        "{verdict}"
    );
}

/// Red for the reused context alone: without Y the only stale answer is X's own, a context
/// requested twice, so `read_commit_unique` holds and `read_commit` fails.
#[test]
#[ignore = "needs spock"]
#[cfg(not(feature = "test-drop-stale-echo"))]
fn r01_without_y_is_red_for_read_commit_alone() {
    let verdict = Walk::deposed(false, 1).check();
    assert_eq!(violated(&verdict), Some("State::read_commit"), "{verdict}");
}

/// Mutation of the red control: a driver that drops the stale echo (`test-drop-stale-echo`) no
/// longer releases the reads, and the strict trace says so as a divergence, not as the
/// invariant. The red control above would fail on it.
#[test]
#[ignore = "needs spock"]
#[cfg(feature = "test-drop-stale-echo")]
fn r01_red_control_catches_a_driver_that_drops_the_stale_echo() {
    let verdict = Walk::deposed_leader(1).check();
    assert!(
        matches!(&verdict, Verdict::Fail(f) if f.kind == Kind::Diverged),
        "{verdict}"
    );
    assert_eq!(violated(&verdict), None);
}

/// Green: the same schedule with a fresh context.
#[test]
#[ignore = "needs spock"]
fn fresh_context_is_green() {
    assert_eq!(Walk::deposed_leader(3).check(), Verdict::Pass);
}

/// Green: reuse after the read completed.
#[test]
#[ignore = "needs spock"]
fn reuse_after_completion_is_green() {
    let mut w = Walk::new();
    w.establish();
    for _ in 0..2 {
        w.read("n1", 1);
        w.send("MsgHeartbeat", "n1", "n2", json!({}));
        w.send("MsgHeartbeatResponse", "n2", "n1", json!({}));
    }
    assert_eq!(w.check(), Verdict::Pass);
}

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

#[derive(Default)]
struct Totals {
    walks: usize,
    first_violating_walk: Option<u64>,
    violating: Vec<u64>,
    unique_ctx_stale: Vec<u64>,
    defects: Vec<u64>,
    requests: usize,
    answered: usize,
    answered_above_one: usize,
    walks_with_reuse: usize,
    known_bug_aborts: Vec<u64>,
    other_aborts: Vec<(u64, String)>,
    refused: Vec<u64>,
}

/// Generated walks (`$SPOCK_WALK_ARGS` weights them) through the real driver, the ledger after
/// every step. Counts the walks to the first violation. A walk that ends in a driver abort at
/// raft.rs:966 (R-05) counts as a known-bug abort, not a pass. Run unprobed: the ledger needs
/// the observation, not a probe per input.
#[test]
#[ignore = "hosted walks"]
fn generated_walks_hit_the_oracle() {
    let spec = root().join("specs/raftrs/raftrs.spock");
    let n: u64 = env("RAFTRS_WALKS", 200);
    let first: u64 = env("RAFTRS_SEED0", 0);
    let steps: u32 = env("RAFTRS_STEPS", 60);
    let mut t = Totals::default();
    remember_panic_site();
    for seed in first..first + n {
        let inputs = harness::shrink::walk(&spec, MODEL, seed, steps)
            .expect("spock walk")
            .0;
        let mut driver = Impl(RaftRs::start(Instance::of_model(MODEL).unwrap()).unwrap());
        let mut last = Findings::default();
        let (mut stale_seen, mut defect_seen) = (false, false);
        for i in &inputs {
            match catch_unwind(AssertUnwindSafe(|| driver.apply(i))) {
                Ok(Ok(Applied::Took)) => {}
                Ok(other) => {
                    eprintln!("walk {seed}: {} {}: {other:?}", i.action, i.args);
                    t.refused.push(seed);
                    break;
                }
                Err(panic) => {
                    let text = panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("");
                    let site = PANIC_AT.lock().map(|s| s.clone()).unwrap_or_default();
                    eprintln!("walk {seed}: driver abort at {site}: {text}");
                    if site.ends_with("raft.rs:966") {
                        t.known_bug_aborts.push(seed);
                    } else {
                        t.other_aborts.push((seed, site));
                    }
                    break;
                }
            }
            last = ledger(&driver.0.observe().unwrap());
            stale_seen |= !last.stale.is_empty();
            defect_seen |= last.stale.iter().any(|s| s.unique);
        }
        t.walks += 1;
        t.requests += last.requests;
        t.answered += last.answered;
        t.answered_above_one += last.answered_above_one;
        t.walks_with_reuse += last.reused as usize;
        if stale_seen {
            t.first_violating_walk.get_or_insert(t.walks as u64);
            t.violating.push(seed);
            eprintln!("walk {seed}: stale {:?} reused {}", last.stale, last.reused);
        }
        if defect_seen {
            t.unique_ctx_stale.push(seed);
            // No context requested twice anywhere in the walk: nothing the stale answer could be
            // collateral of, so a stale read for a caller that followed the contract.
            if is_defect(&last) {
                t.defects.push(seed);
            }
        }
    }
    eprintln!(
        "READ-LEDGER {}",
        json!({
            "walks": t.walks,
            "first_violating_walk": t.first_violating_walk,
            "violating": t.violating,
            "unique_ctx_stale": t.unique_ctx_stale,
            "defects": t.defects,
            "requests": t.requests,
            "answered": t.answered,
            "answered_floor_above_1": t.answered_above_one,
            "walks_with_reused_ctx": t.walks_with_reuse,
            "known_bug_aborts": t.known_bug_aborts,
            "other_aborts": t.other_aborts,
            "refused": t.refused,
        })
    );
    assert!(t.refused.is_empty(), "the driver refused model steps");
    assert!(
        t.defects.is_empty(),
        "a stale read in a walk that reused no context: {:?}",
        t.defects
    );
    assert!(t.answered > 0, "the walks never completed a read");
}

/// A read the node does not accept (a follower with no leader drops it) leaves no request in
/// the record, so the oracle cannot call its absence a stale answer.
#[test]
fn asks_are_recorded_only_where_the_node_accepts_the_read() {
    let mut w = Walk::new();
    // No leader yet: a read at a follower with no leader is dropped and recorded nowhere.
    w.read("n2", 1);
    let obs: BTreeMap<_, _> = w.observation().asks.unwrap().0.into_iter().collect();
    assert!(obs.values().all(|a| a.is_empty()), "{obs:?}");
}

/// The walk's inputs on a fresh driver without the model: the ledger at the end, or where a
/// driver abort stopped it.
fn dry_run(inputs: &[Input]) -> Findings {
    let mut driver = Impl(RaftRs::start(Instance::of_model(MODEL).unwrap()).unwrap());
    for i in inputs {
        if !matches!(
            catch_unwind(AssertUnwindSafe(|| driver.apply(i))),
            Ok(Ok(Applied::Took))
        ) {
            break;
        }
    }
    ledger(&driver.0.observe().unwrap())
}

/// Strict walks of `wide_read` through the harness (`$RAFTRS_PROBES=0` unprobed, else every input
/// probed in every state). One `READ-WALK` JSON line per walk with its verdict as structured
/// fields (`kind`, `probe`, `trigger`, or the raft-rs line of a panic), then one `READ-SUMMARY`
/// line; the hosted gate reads those and nothing else. A failing walk does not end the test, so
/// the gate sees every walk; the gate decides what a failure means.
#[test]
#[ignore = "hosted strict walks: RAFTRS_WALKS, RAFTRS_SEED0, RAFTRS_STEPS, RAFTRS_PROBES"]
fn strict_walks_report_structurally() {
    use harness::Witness;
    use std::collections::HashSet;
    let spec = root().join("specs/raftrs/raftrs.spock");
    let n: u64 = env("RAFTRS_WALKS", 20);
    let first: u64 = env("RAFTRS_SEED0", 0);
    let steps: u32 = env("RAFTRS_STEPS", 60);
    let probes = if std::env::var("RAFTRS_PROBES").as_deref() == Ok("0") {
        vec![]
    } else {
        common::probes(MODEL)
    };
    remember_panic_site();
    let (mut errors, mut requests) = (0, 0);
    for seed in first..first + n {
        let inputs = match harness::shrink::walk(&spec, MODEL, seed, steps) {
            Ok((inputs, _)) => inputs,
            Err(e) => {
                errors += 1;
                eprintln!(
                    "READ-WALK {}",
                    json!({"seed": seed, "verdict": "error", "detail": e})
                );
                continue;
            }
        };
        // The requests the node accepted and whether any context was reused, on the driver alone.
        let seen = dry_run(&inputs);
        requests += seen.requests;
        let w = Witness {
            action: format!("walk {seed}"),
            inputs,
            probe: None,
        };
        let target = Impl(RaftRs::start(Instance::of_model(MODEL).unwrap()).unwrap());
        let run = catch_unwind(AssertUnwindSafe(|| {
            harness::replay(&spec, MODEL, target, &w, &probes, true, &mut HashSet::new())
        }));
        let mut line = match run {
            Err(_) => json!({"seed": seed, "verdict": "panic",
                "site": PANIC_AT.lock().map(|s| s.clone()).unwrap_or_default()}),
            Ok(Err(e)) => json!({"seed": seed, "verdict": "error", "detail": e.to_string()}),
            Ok(Ok(Verdict::Pass)) => json!({"seed": seed, "verdict": "pass"}),
            Ok(Ok(Verdict::Fail(f))) => json!({"seed": seed, "verdict": "fail", "kind": f.kind,
                "probe": f.probe, "trigger": f.trigger.action, "at": f.at, "whys": f.whys}),
            Ok(Ok(other)) => json!({"seed": seed, "verdict": "other", "detail": other.to_string()}),
        };
        line["reused"] = json!(seen.reused);
        if line["verdict"] == "error" {
            errors += 1;
        }
        eprintln!("READ-WALK {line}");
    }
    eprintln!(
        "READ-SUMMARY {}",
        json!({"walks": n, "seed0": first, "steps": steps, "probed": !probes.is_empty(), "errors": errors, "requests": requests})
    );
}
