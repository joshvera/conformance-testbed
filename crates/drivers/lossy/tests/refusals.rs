//! The refusals testbed (spock-testgen/refusals-testbed-design.md): every input is probed
//! after every step of every generated witness (guard goals and a seek model), under `lossy` and `lossy_retransmit`, with
//! each fault policy, and each refusal gets every arm's verdict (see `harness::refusals`).
//! One JSON record per refused probe goes to `target/refusals/<mutant>.jsonl`, where
//! `<mutant>` is `$REFUSALS_MUTANT` (`correct` by default); `cargo xtask refusals` seeds
//! each mutant, runs this, and folds the records into tables.
//!
//! Needs `spock` on the PATH or `$SPOCK_BIN`.

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use harness::refusals::{Execution, Footprints, Oracle, Prober};
use harness::{Input, Target, Witness};
use lossy_driver::Lossy;
use lossy_driver::generated::{Action, Driver, State, dispatch};
use serde_json::{Value, json};

const VISIBLE: &str = "lossy_visible";
const MODELS: &[&str] = &["lossy", "lossy_retransmit"];

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/lossy/paxos_lossy.spock")
}

#[derive(Clone)]
struct Impl(Lossy);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(
                lossy_driver::generated::DriverError
            ))? {
                lossy_driver::generated::Applied::Took => harness::Applied::Took,
                lossy_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                lossy_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(
            lossy_driver::generated::DriverError
        ))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

/// The spec's footprints at field grain, by hand (RFD0017 has no `footprint.rs` yet). A
/// guard reads the fields of its `require`s and the domain `next` draws its arguments from.
static FOOTPRINTS: Footprints = Footprints {
    guards: &[
        ("State::phase1b", "domain", &["inflight_1a"]),
        ("State::phase1b", "1", &["inflight_1a"]),
        ("State::phase1b", "2", &["max_bal"]),
        ("State::phase2a", "1", &["phase2a"]),
        ("State::phase2a", "2", &["phase1b"]),
        ("State::phase2a", "3", &["phase1b"]),
        ("State::phase2b", "domain", &["inflight_2a"]),
        ("State::phase2b", "1", &["inflight_2a"]),
        ("State::phase2b", "2", &["max_bal"]),
        ("State::lose_1a", "1", &["inflight_1a"]),
        ("State::resend_1a", "1", &["phase1a", "inflight_1a"]),
        ("State::lose_2a", "domain", &["inflight_2a"]),
        ("State::lose_2a", "1", &["inflight_2a"]),
    ],
    writes: WRITES,
    goals: GOALS,
};

const WRITES: &[(&str, &[&str])] = &[
    ("State::phase1a", &["phase1a", "inflight_1a"]),
    ("State::phase1b", &["max_bal", "phase1b"]),
    ("State::phase2a", &["phase2a", "inflight_2a"]),
    (
        "State::phase2b",
        &["max_bal", "max_vbal", "max_val", "phase2b"],
    ),
    ("State::lose_1a", &["inflight_1a"]),
    ("State::resend_1a", &["inflight_1a"]),
    ("State::lose_2a", &["inflight_2a"]),
];

const GOALS: &[(&str, &[&str])] = &[("trap_prepare_lost", &["phase1a", "inflight_1a", "max_bal"])];

/// F1: the table with `inflight_1a` left out of phase1b's guards, a footprint bug.
static WRONG: Footprints = Footprints {
    guards: &[
        ("State::phase1b", "2", &["max_bal"]),
        ("State::phase2a", "1", &["phase2a"]),
        ("State::phase2a", "2", &["phase1b"]),
        ("State::phase2a", "3", &["phase1b"]),
        ("State::phase2b", "domain", &["inflight_2a"]),
        ("State::phase2b", "1", &["inflight_2a"]),
        ("State::phase2b", "2", &["max_bal"]),
        ("State::lose_1a", "1", &["inflight_1a"]),
        ("State::resend_1a", "1", &["phase1a", "inflight_1a"]),
        ("State::lose_2a", "domain", &["inflight_2a"]),
        ("State::lose_2a", "1", &["inflight_2a"]),
    ],
    writes: WRITES,
    goals: GOALS,
};

/// Network faults the driver injects around a witness's steps. Each is a correct behavior
/// of the model; under `lossy` none is logged, under `lossy_retransmit` losses are.
#[derive(Clone, Copy, Debug)]
enum Policy {
    /// Only the hidden steps the witness itself takes.
    Witness,
    /// A 1a message is lost right after its first delivery, and resent before the next.
    LoseAfterDeliver,
    /// Every 2a message the rest of the witness doesn't deliver is lost: loss only disables.
    LoseTwoAEagerly,
}

const POLICIES: &[Policy] = &[
    Policy::Witness,
    Policy::LoseAfterDeliver,
    Policy::LoseTwoAEagerly,
];

fn input(action: &str, arg: Value) -> Input {
    Input {
        action: action.to_string(),
        args: json!([arg]),
    }
}

fn has(observed: &Value, field: &str, v: &Value) -> bool {
    observed[field].as_array().is_some_and(|xs| xs.contains(v))
}

impl Policy {
    fn before(self, observed: &Value, next: &Input) -> Vec<Input> {
        match self {
            Policy::LoseAfterDeliver if next.action == "State::phase1b" => {
                let b = &next.args[1];
                if has(observed, "phase1a", b) && !has(observed, "inflight_1a", b) {
                    vec![input("State::resend_1a", b.clone())]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        }
    }

    fn after(self, observed: &Value, done: &Input, rest: &[Input]) -> Vec<Input> {
        match self {
            Policy::Witness => vec![],
            Policy::LoseAfterDeliver if done.action == "State::phase1b" => {
                let b = &done.args[1];
                if has(observed, "inflight_1a", b) {
                    vec![input("State::lose_1a", b.clone())]
                } else {
                    vec![]
                }
            }
            Policy::LoseAfterDeliver => vec![],
            Policy::LoseTwoAEagerly => observed["inflight_2a"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| {
                    !rest.iter().any(|i| {
                        (i.action == "State::phase2b" && &i.args[1] == *m)
                            || (i.action == "State::lose_2a" && &i.args[0] == *m)
                    })
                })
                .map(|m| input("State::lose_2a", m.clone()))
                .collect(),
        }
    }
}

fn witnesses(model: &str) -> (State, Vec<Witness>) {
    let init: State = serde_json::from_value(harness::init(&spec(), model).expect("spock walk"))
        .expect("an initial state");
    // Guard goals, not walks: a walk's own hidden steps collide with the fault policies'
    // (a policy loses a message the walk then tries to lose).
    let mut ws = harness::guards(&spec(), model).expect("spock check --cover guards");
    ws.push(harness::seek(&spec(), "seek_prepare_lost").expect("a lost prepare"));
    (init, ws)
}

/// Runs `w` under `policy`, probing after every step.
fn run(prober: &mut Prober, init: &State, w: &Witness, policy: Policy, ctx: &Value) {
    let mut exec = Execution::new(Impl(Lossy::init(init).expect("start the implementation")))
        .expect("observe the initial state");
    prober.probe(&exec, ctx).expect("spock");
    for (i, step) in w.inputs.iter().enumerate() {
        let faults = policy.before(&exec.target.observe().expect("observe"), step);
        let mut steps: Vec<Input> = faults;
        steps.push(step.clone());
        for s in &steps {
            match exec.step(s, prober.is_hidden(s)).expect("the driver") {
                harness::Applied::Took => {}
                harness::Applied::Refused(why) => {
                    prober.refused_step(ctx, s, &why);
                    return;
                }
                harness::Applied::Unsupported(_) => return,
            }
            prober.probe(&exec, ctx).expect("spock");
        }
        let observed = exec.target.observe().expect("observe");
        for fault in policy.after(&observed, step, &w.inputs[i + 1..]) {
            match exec
                .step(&fault, prober.is_hidden(&fault))
                .expect("the driver")
            {
                harness::Applied::Took => {}
                harness::Applied::Refused(why) => {
                    prober.refused_step(ctx, &fault, &why);
                    return;
                }
                harness::Applied::Unsupported(_) => return,
            }
            prober.probe(&exec, ctx).expect("spock");
        }
    }
    prober.finish(&exec, ctx).expect("spock");
}

#[test]
fn every_refusal_gets_every_arm() {
    let mutant = std::env::var("REFUSALS_MUTANT").unwrap_or_else(|_| "correct".into());
    let all: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect();
    let mut records = vec![];
    let mut oracle = Some(Oracle::new(&spec()));
    for model in MODELS {
        let hidden = harness::hidden(&spec(), model)
            .expect("spock check --cover guards")
            .expect("a spock that lists hidden actions");
        let (init, ws) = witnesses(model);
        for policy in POLICIES {
            let start = Instant::now();
            let mut prober = Prober::new(
                oracle.take().unwrap(),
                model,
                VISIBLE,
                &hidden,
                all.clone(),
                &FOOTPRINTS,
                &WRONG,
            );
            for w in &ws {
                let ctx = json!({
                    "mutant": mutant, "policy": format!("{policy:?}"), "witness": w.action,
                });
                run(&mut prober, &init, w, *policy, &ctx);
            }
            let refusals = prober
                .records
                .iter()
                .filter(|r| r["kind"] == "refusal")
                .count();
            eprintln!(
                "{mutant} {model} {policy:?}: {refusals} refusals, {:.1} s",
                start.elapsed().as_secs_f64()
            );
            let largest = prober
                .records
                .iter()
                .filter_map(|r| r["closure"].as_u64())
                .max()
                .unwrap_or(0);
            records.append(&mut prober.records);
            let mut o = prober.oracle;
            records.push(json!({
                "kind": "cost", "mutant": mutant, "model": model,
                "policy": format!("{policy:?}"), "cost": o.take_cost(),
                "largest_closure": largest, "secs": start.elapsed().as_secs_f64(),
            }));
            oracle = Some(o);
        }
        // A5: the lints over the table, scored against what `--cover guards` reports.
        let guards = harness::guards(&spec(), model)
            .expect("spock check --cover guards")
            .into_iter()
            .map(|w| w.action)
            .collect::<Vec<_>>();
        records.push(json!({
            "kind": "lints", "mutant": mutant, "model": model,
            "warnings": FOOTPRINTS.lints(&hidden), "guards_reached": guards,
        }));
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../target/refusals");
    std::fs::create_dir_all(&dir).unwrap();
    let mut out = std::fs::File::create(dir.join(format!("{mutant}.jsonl"))).unwrap();
    for r in &records {
        writeln!(out, "{r}").unwrap();
    }
    // The correct implementation never takes a step the model refuses, never refuses with
    // an effect, and logs runs both models accept; and A1 is the closure's "some".
    if mutant == "correct" {
        let bad: Vec<_> = records
            .iter()
            .filter(|r| {
                [
                    "taken, model refuses",
                    "refusal with effect",
                    "log mismatch",
                    "witness step refused",
                ]
                .contains(&r["kind"].as_str().unwrap_or(""))
                    || r["a1_agrees_with_closure"] == false
            })
            .collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
