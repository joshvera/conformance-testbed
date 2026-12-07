//! Replays behaviors the checker generates against the implementation and checks what it
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Two tiers: a shortest behavior ending in each action (`--cover actions`), and the
//! coverage goals of the seek models in the spec, where every input is also probed.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use paxos_driver::Paxos;
use paxos_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

const MODEL: &str = "three_acceptors";

const SEEK: &[&str] = &[
    "seek_promise_blocked",
    "seek_vote_blocked",
    "seek_propose_twice",
    "seek_propose_without_quorum",
    "seek_propose_after_vote",
];

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/paxos/paxos.spock")
}

#[derive(Clone)]
struct Impl(Paxos);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(|e| harness::DriverError(e.0))? {
                paxos_driver::generated::Applied::Took => harness::Applied::Took,
                paxos_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                paxos_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(|e| harness::DriverError(e.0))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError(e.to_string()))
    }
}

/// Every input of `three_acceptors`: each action with each argument its types allow, as the
/// generated `Action::all()` lists them, without the acceptors only bigger models have.
fn probes() -> Vec<Input> {
    Action::all()
        .iter()
        .filter(|a| paxos_driver::in_model(MODEL, &a.args()))
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect()
}

fn run(witnesses: &[Witness], init: &State, probes: &[Input], strict: bool) -> Vec<String> {
    run_on(MODEL, witnesses, init, probes, strict)
}

fn run_on(
    model: &str,
    witnesses: &[Witness],
    init: &State,
    probes: &[Input],
    strict: bool,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let target = Impl(Paxos::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), model, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<26} {} steps  {verdict}", w.action, w.inputs.len());
        if let Verdict::Fail(failure) = &verdict {
            eprintln!("  signature: {}", failure.signature());
            failed.push(w.action.clone());
        }
    }
    failed
}

#[test]
fn every_action_witness_conforms() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    assert!(cover.missed.is_empty(), "missed: {:?}", cover.missed);
    assert_eq!(cover.witnesses.len(), 4);
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let failed = run(&cover.witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_coverage_goal_conforms_under_probes() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    for model in SEEK {
        witnesses.push(harness::seek(&spec(), model).expect("a seek model's counterexample"));
    }
    let failed = run(&witnesses, &init, &probes(), false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The goals tier, where a refusal of an input the model enables also fails.
#[test]
fn every_coverage_goal_conforms_strictly() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    for model in SEEK {
        witnesses.push(harness::seek(&spec(), model).expect("a seek model's counterexample"));
    }
    let failed = run(&witnesses, &init, &probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Witnesses `spock check --cover guards` generates: one per action, and one per guard
/// of each action `next` calls, ending where that guard alone is false. Each guard's
/// witness then tries the input its guard disables, and nothing else.
fn guard_witnesses() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    (init, witnesses)
}

#[test]
fn every_guard_witness_conforms() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The generated guard tier, where a refusal of an input the model enables also fails.
#[test]
fn every_guard_witness_conforms_strictly() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The generated guard tier with every input probed after every step, as the hand-written
/// goals are.
#[test]
fn every_guard_witness_conforms_strictly_under_probes() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

fn write_witnesses() -> (State, Vec<Witness>) {
    let (init, mut witnesses) = guard_witnesses();
    witnesses.extend(harness::writes(&spec(), MODEL).expect("spock check --cover writes"));
    (init, witnesses)
}

#[test]
fn every_write_witness_conforms_strictly() {
    let (init, witnesses) = write_witnesses();
    let failed = run(&witnesses, &init, &[], true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The write tier on the walk model, `three_ballots`, every input probed (eval/sizes/PREREG.md,
/// experiment W): with a third ballot a leader can hear of votes in two ballots with different
/// values, the only models where the highest vote and the lowest differ.
#[test]
fn every_write_witness_conforms_strictly_at_three_ballots() {
    let started = std::time::Instant::now();
    let witnesses =
        harness::writes(&spec(), "three_ballots").expect("spock check --cover writes");
    let generated = started.elapsed().as_secs_f64();
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let started = std::time::Instant::now();
    let failed = run_on("three_ballots", &witnesses, &init, &probes(), true);
    eprintln!(
        "writes at three_ballots: {} witnesses, generated in {generated:.2}s, replayed in {:.2}s, {} failed",
        witnesses.len(),
        started.elapsed().as_secs_f64(),
        failed.len()
    );
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Every input of `three_ballots`: `probes()` plus the third ballot's, which the generated
/// `Action::all()` (over `four_acceptors`' two ballots) leaves out.
fn three_ballot_probes() -> Vec<Input> {
    let mut all = probes();
    let input = |action: &str, args: Value| Input {
        action: format!("State::{action}"),
        args,
    };
    all.push(input("phase1a", serde_json::json!([2])));
    for a in ["a1", "a2", "a3"] {
        all.push(input("phase1b", serde_json::json!([a, 2])));
        for v in ["v1", "v2"] {
            all.push(input("phase2b", serde_json::json!([a, {"bal": 2, "val": v}])));
        }
    }
    for v in ["v1", "v2"] {
        all.push(input("phase2a", serde_json::json!([2, v])));
    }
    all
}

/// Experiment W's hand-written goal (eval/sizes/PREREG.md): `seek_mixed_votes`'
/// counterexample, every `three_ballots` input probed.
#[test]
fn mixed_votes_witness_conforms_strictly() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let witness = harness::seek(&spec(), "seek_mixed_votes").expect("a counterexample");
    let failed = run_on("three_ballots", &[witness], &init, &three_ballot_probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", "four_acceptors"])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let checked_in = include_str!("../src/generated.rs");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        checked_in,
        "regenerate src/generated.rs"
    );
}

/// Random walks of `three_ballots` (`spock walk`), each replayed strictly; the first failing
/// walks are shrunk. Run by `cargo xtask shrink`, configured by `cargo xtask shrink`'s flags (see
/// `harness::shrink::Plan::from_env`); also a plain check that walks conform.
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shrink_walks() {
    const WALK_MODEL: &str = "three_ballots";
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let plan = harness::shrink::Plan::from_env();
    let records =
        harness::shrink::walks(&spec(), WALK_MODEL, &make, &probes(), &plan).expect("spock");
    harness::shrink::emit(&records);
}

/// The golden pins (`cargo xtask golden`: one shrunk case per mutant, with its passing input)
/// pass on the correct implementation, and the model still takes their inputs.
#[test]
fn golden_pins_pass() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/paxos");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin paxos`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pins");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Each pin under the plan's `pins` fails with the signature its read records, and its passing
/// input passes: `cargo xtask golden check` runs this under each mutant.
#[test]
#[ignore = "cargo xtask golden runs it"]
fn pinned_cases_show_their_bug() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}
