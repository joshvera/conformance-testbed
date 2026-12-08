//! Replays the witnesses `spock check --cover actions` gives for the lossy models, inputs
//! only. A witness's hidden steps are driven too but left out of the model's log; the twin
//! log keeps them and is checked against `lossy_visible`. Needs `spock` on the PATH or
//! `$SPOCK_BIN`.

use std::path::PathBuf;

use harness::refusals::Execution;
use harness::{Input, Target, Verdict};
use lossy_driver::Lossy;
use lossy_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/lossy/paxos_lossy.spock")
}

#[derive(Clone)]
struct Impl(Lossy);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(lossy_driver::generated::DriverError))? {
                lossy_driver::generated::Applied::Took => harness::Applied::Took,
                lossy_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                lossy_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(lossy_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

fn replays(model: &str) {
    let cover = harness::cover(&spec(), model).expect("spock check --cover actions");
    assert!(
        cover.missed.is_empty(),
        "missed: {:?}",
        cover.missed
    );
    let hidden = cover
        .hidden
        .clone()
        .expect("a spock that lists hidden actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    witnesses.push(harness::seek(&spec(), "seek_prepare_lost").expect("a lost prepare"));
    for w in &witnesses {
        let mut exec = Execution::new(Impl(Lossy::init(&init).unwrap())).expect("observe");
        for input in &w.inputs {
            let hide = hidden.contains(&input.action);
            let applied = exec.step(input, hide).expect("the driver");
            assert_eq!(
                applied,
                harness::Applied::Took,
                "{}: {}",
                w.action,
                input.action
            );
        }
        let log = harness::check(&spec(), model, &exec.log).expect("spock trace");
        let twin = harness::check(&spec(), "lossy_visible", &exec.twin).expect("spock trace");
        eprintln!(
            "{model} {:<20} {} logged of {}  {log} / twin {twin}",
            w.action,
            exec.log.steps(),
            exec.twin.steps()
        );
        assert_eq!((log, twin), (Verdict::Pass, Verdict::Pass), "{}", w.action);
    }
}

#[test]
fn every_witness_conforms_with_losses_hidden() {
    replays("lossy");
}

#[test]
fn every_witness_conforms_with_resends_hidden() {
    replays("lossy_retransmit");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", "lossy_visible"])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        include_str!("../src/generated.rs"),
        "regenerate src/generated.rs"
    );
}
