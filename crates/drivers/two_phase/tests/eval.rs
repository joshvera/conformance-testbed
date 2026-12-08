//! The evidence program's hook (`cargo xtask eval`): replays frozen family witnesses and walks
//! the default tier against the implementation as it stands. Ignored: xtask runs it.

use std::path::{Path, PathBuf};

use harness::eval::{Plan, Subject};
use harness::{Input, Target};
use two_phase_driver::TwoPhase;
use two_phase_driver::generated::{Action, Applied, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
struct Impl(TwoPhase);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(match dispatch(&mut self.0, &action).map_err(harness::from_generated!(two_phase_driver::generated::DriverError))? {
            Applied::Took => harness::Applied::Took,
            Applied::Refused(why) => harness::Applied::Refused(why),
            Applied::Unsupported(why) => harness::Applied::Unsupported(why),
        })
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(two_phase_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    let spec = root().join("specs/two_phase/two_phase.spock");
    let cover = harness::cover(&spec, "three_rms").expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let make = || Impl(TwoPhase::init(&init).expect("start the implementation"));
    let probes = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect();
    let subject = Subject {
        spec,
        model: "three_rms",
        walk_model: "three_rms",
        probes,
        make: &make,
        cover_args: &[],
    };
    harness::eval::run(&subject, &Plan::read(&root()));
}
