//! Replays behaviors the checker generates against Hypothesis's UnrelatedCall machine and
//! checks what it observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! A shrinking benchmark: Hypothesis's own test asserts the case it shrinks to, and
//! `shortest_failing` finds the shortest failing input here by search.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use serde_json::Value;
use unrelated_driver::Unrelated;
use unrelated_driver::generated::{Action, Driver, State, dispatch};

const MODEL: &str = "small";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/unrelated/unrelated.spock")
}

#[derive(Clone)]
struct Impl(Unrelated);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(unrelated_driver::generated::DriverError))? {
                unrelated_driver::generated::Applied::Took => harness::Applied::Took,
                unrelated_driver::generated::Applied::Refused(why) => {
                    harness::Applied::Refused(why)
                }
                unrelated_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(unrelated_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

/// Every input of `small`, as the generated `Action::all()` lists them.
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
        let target = Impl(Unrelated::init(init).expect("start the implementation"));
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

fn init() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    (init, cover.witnesses)
}

#[test]
fn every_action_witness_conforms() {
    let (init, witnesses) = init();
    assert_eq!(witnesses.len(), 4);
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Guard witnesses from `spock check --cover guards`, strict, with every input probed
/// after every step.
#[test]
fn every_guard_witness_conforms_strictly_under_probes() {
    let (init, mut witnesses) = init();
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    let failed = run(&witnesses, &init, &probes(), true);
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
/// are shrunk. Run by `cargo xtask shrink unrelated`, configured by `cargo xtask shrink`'s flags (see
/// `harness::shrink::Plan::from_env`).
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shrink_walks() {
    let (init, _) = init();
    let make = || Impl(Unrelated::init(&init).expect("start the implementation"));
    let plan = harness::shrink::Plan::from_env();
    let records = harness::shrink::walks(&spec(), MODEL, &make, &probes(), &plan).expect("spock");
    harness::shrink::emit(&records);
}

/// The golden pins (`cargo xtask golden`: one shrunk case per mutant, with its passing input)
/// pass on the correct implementation, and the model still takes their inputs.
#[test]
fn golden_pins_pass() {
    let (init, _) = init();
    let make = || Impl(Unrelated::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/unrelated");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin unrelated`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let (init, _) = init();
    let make = || Impl(Unrelated::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pins");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Each pin under the plan's `pins` fails with the signature its read records, and its passing
/// input passes: `cargo xtask golden check` runs this under each mutant.
#[test]
#[ignore = "cargo xtask golden runs it"]
fn pinned_cases_show_their_bug() {
    let (init, _) = init();
    let make = || Impl(Unrelated::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// The shortest input the model takes on which the implementation fails, by breadth-first
/// search over every input of `small`; the ground truth `cargo xtask shrink` scores the
/// shrunk cases against. Writes one JSON record to the plan's `out`.
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shortest_failing() {
    let (init, _) = init();
    let make = || Impl(Unrelated::init(&init).expect("start the implementation"));
    let record = harness::shrink::shortest(&spec(), MODEL, &make, &probes(), 8).expect("spock");
    harness::shrink::emit(&[record]);
}
