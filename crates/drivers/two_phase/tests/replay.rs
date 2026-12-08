//! Replays behaviors the checker generates against the two-phase commit and checks
//! what it observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use serde_json::Value;
use two_phase_driver::TwoPhase;
use two_phase_driver::generated::{Action, Applied, Driver, State, dispatch};

const MODEL: &str = "three_rms";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/two_phase/two_phase.spock")
}

#[derive(Clone)]
struct Impl(TwoPhase);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(
                two_phase_driver::generated::DriverError
            ))? {
                Applied::Took => harness::Applied::Took,
                Applied::Refused(why) => harness::Applied::Refused(why),
                Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(
            two_phase_driver::generated::DriverError
        ))?;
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
        let target = Impl(TwoPhase::init(init).expect("start the implementation"));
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

/// Guard witnesses from `spock check --cover guards`, strict, with every input probed
/// after every step.
#[test]
fn every_guard_witness_conforms_strictly_under_probes() {
    let init = init();
    let witnesses = harness::guards(&spec(), MODEL).expect("spock check --cover guards");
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
