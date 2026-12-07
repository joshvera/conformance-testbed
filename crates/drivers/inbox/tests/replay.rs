//! Replays behaviors the checker generates against the inbox poller and checks what it
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! The generated tiers (a shortest behavior per action, and per guard) are short; the
//! window's bugs need longer inputs, which random walks reach (`shrink_walks`).

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use inbox_driver::Inbox;
use inbox_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

const MODEL: &str = "small";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/inbox/inbox.spock")
}

#[derive(Clone)]
struct Impl(Inbox);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(inbox_driver::generated::DriverError))? {
                inbox_driver::generated::Applied::Took => harness::Applied::Took,
                inbox_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                inbox_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(inbox_driver::generated::DriverError))?;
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
        let target = Impl(Inbox::init(init).expect("start the implementation"));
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
    assert_eq!(witnesses.len(), 3);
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
/// are shrunk. Run by `cargo xtask shrink inbox`, configured by `cargo xtask shrink`'s flags (see
/// `harness::shrink::Plan::from_env`).
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shrink_walks() {
    let (init, _) = init();
    let make = || Impl(Inbox::init(&init).expect("start the implementation"));
    let plan = harness::shrink::Plan::from_env();
    let records = harness::shrink::walks(&spec(), MODEL, &make, &probes(), &plan).expect("spock");
    harness::shrink::emit(&records);
}

/// The golden pins (`cargo xtask golden`: one shrunk case per mutant, with its passing input)
/// pass on the correct implementation, and the model still takes their inputs.
#[test]
fn golden_pins_pass() {
    let (init, _) = init();
    let make = || Impl(Inbox::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/inbox");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin inbox`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let (init, _) = init();
    let make = || Impl(Inbox::init(&init).expect("start the implementation"));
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
    let make = || Impl(Inbox::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}
