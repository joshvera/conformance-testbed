//! Replays behaviors the checker generates against the implementation and checks what it
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Tiers: the coverage goals of the seek models in the spec, where every input is also
//! probed; generated guard goals (`--cover guards`); and guards with writes (`--cover writes`).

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
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(
                paxos_driver::generated::DriverError
            ))? {
                paxos_driver::generated::Applied::Took => harness::Applied::Took,
                paxos_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                paxos_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(
            paxos_driver::generated::DriverError
        ))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

/// Every input of `three_acceptors`: each action with each argument its types allow, as the
/// generated `Action::all()` lists them.
fn probes() -> Vec<Input> {
    Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect()
}

fn run(witnesses: &[Witness], init: &State, probes: &[Input], strict: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let target = Impl(Paxos::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), MODEL, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<26} {} steps  {verdict}", w.action, w.inputs.len());
        if let Verdict::Fail(failure) = &verdict {
            eprintln!("  signature: {}", failure.signature());
            failed.push(w.action.clone());
        }
    }
    failed
}

fn init() -> State {
    serde_json::from_value(harness::init(&spec(), MODEL).expect("spock walk --steps 0"))
        .expect("an initial state")
}

/// The model takes every action (the search behind `--cover guards` reaches each one).
#[test]
fn every_action_is_reachable() {
    let missed = harness::unreached(&spec(), MODEL).expect("spock check --cover guards");
    assert!(missed.is_empty(), "missed: {missed:?}");
}

/// The seek models' counterexamples.
fn seek_witnesses() -> Vec<Witness> {
    SEEK.iter()
        .map(|model| harness::seek(&spec(), model).expect("a seek model's counterexample"))
        .collect()
}

#[test]
fn every_coverage_goal_conforms_under_probes() {
    let failed = run(&seek_witnesses(), &init(), &probes(), false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The goals tier, where a refusal of an input the model enables also fails.
#[test]
fn every_coverage_goal_conforms_strictly() {
    let failed = run(&seek_witnesses(), &init(), &probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Witnesses `spock check --cover guards` generates: one per guard of each action `next`
/// calls, ending where that guard alone is false. Each then tries the input its guard
/// disables, and nothing else.
fn guard_witnesses() -> (State, Vec<Witness>) {
    let witnesses = harness::guards(&spec(), MODEL).expect("spock check --cover guards");
    (init(), witnesses)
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

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", MODEL])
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
    let init = init();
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
    let init = init();
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/paxos");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin paxos`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let init = init();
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
    let init = init();
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}
