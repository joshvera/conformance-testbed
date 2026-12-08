//! Replays behaviors the checker generates against the Multi-Paxos implementation and checks
//! what it observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Tiers: a shortest behavior ending in each action (`--cover actions`); then also one
//! ending where each guard alone is false (`--cover guards`), trying the input it
//! disables; then strictly; then with every input tried after every step. Separately, guards
//! and writes (`--cover writes`): one behavior to a state where each wrong version of what an
//! action writes would write something else, ending in the input it then takes, strictly.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use multipaxos_driver::MultiPaxos;
use multipaxos_driver::generated::{Action, Driver, OMITTED, State, dispatch};
use serde_json::Value;

const MODEL: &str = "small";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/multipaxos/multipaxos.spock")
}

#[derive(Clone)]
struct Impl(MultiPaxos);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(multipaxos_driver::generated::DriverError))? {
                multipaxos_driver::generated::Applied::Took => harness::Applied::Took,
                multipaxos_driver::generated::Applied::Refused(why) => {
                    harness::Applied::Refused(why)
                }
                multipaxos_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(multipaxos_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

/// Every input of `small`: each action with each argument its types allow.
fn probes() -> Vec<Input> {
    assert!(
        OMITTED.is_empty(),
        "some actions have no finite input list: {OMITTED:?}"
    );
    Action::all()
        .iter()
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
        let target = Impl(MultiPaxos::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), model, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<40} {} steps  {verdict}", w.action, w.inputs.len());
        if let Verdict::Fail(failure) = &verdict {
            eprintln!("  signature: {}", failure.signature());
            failed.push(w.action.clone());
        }
    }
    failed
}

fn action_witnesses() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    assert!(cover.missed.is_empty(), "missed: {:?}", cover.missed);
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    (init, cover.witnesses)
}

fn guard_witnesses() -> (State, Vec<Witness>) {
    let (init, mut witnesses) = action_witnesses();
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    (init, witnesses)
}

#[test]
fn every_action_witness_conforms() {
    let (init, witnesses) = action_witnesses();
    assert_eq!(witnesses.len(), 7);
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_guard_witness_conforms() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_guard_witness_conforms_strictly() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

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

/// The same with a third ballot, where a leader can hear of votes for one slot in two
/// ballots: the only models where the highest vote and the lowest differ. The search stops
/// after 600,000 states, deep enough for that goal (12 steps).
#[test]
fn every_write_witness_conforms_strictly_at_three_ballots() {
    let (init, _) = action_witnesses();
    let witnesses = harness::writes_within(&spec(), "three_ballots", Some(600_000))
        .expect("spock check --cover writes");
    let failed = run_on("three_ballots", &witnesses, &init, &[], true);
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

/// Random walks of `small` (`spock walk`), each replayed strictly; the first failing walks
/// are shrunk. Run by `cargo xtask shrink`, configured by `cargo xtask shrink`'s flags (see
/// `harness::shrink::Plan::from_env`).
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shrink_walks() {
    let (init, _) = action_witnesses();
    let make = || Impl(MultiPaxos::init(&init).expect("start the implementation"));
    let plan = harness::shrink::Plan::from_env();
    // `--model three_ballots` walks the model with a third ballot; the probes are still
    // `small`'s inputs.
    let records = harness::shrink::walks(&spec(), MODEL, &make, &probes(), &plan).expect("spock");
    harness::shrink::emit(&records);
}

/// The golden pins (`cargo xtask golden`: one shrunk case per mutant, with its passing input)
/// pass on the correct implementation, and the model still takes their inputs.
#[test]
fn golden_pins_pass() {
    let (init, _) = action_witnesses();
    let make = || Impl(MultiPaxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/multipaxos");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin multipaxos`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let (init, _) = action_witnesses();
    let make = || Impl(MultiPaxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pins");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Each pin under the plan's `pins` fails with the signature its read records, and its passing
/// input passes: `cargo xtask golden check` runs this under each mutant.
#[test]
#[ignore = "cargo xtask golden runs it"]
fn pinned_cases_show_their_bug() {
    let (init, _) = action_witnesses();
    let make = || Impl(MultiPaxos::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}
