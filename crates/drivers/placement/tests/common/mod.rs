//! What the placement tests share: the implementation as a harness target and the model's inputs.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use placement_driver::Placement;
use placement_driver::generated::{Action, Applied, Driver, State, dispatch};
use harness::eval::{Plan, Subject};
use harness::{Input, Target};
use serde_json::Value;

pub const MODEL: &str = "small";

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

pub fn spec() -> PathBuf {
    root().join("specs/placement/placement.spock")
}

#[derive(Clone)]
pub struct Impl(pub Placement);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(placement_driver::generated::DriverError))? {
                Applied::Took => harness::Applied::Took,
                Applied::Refused(why) => harness::Applied::Refused(why),
                Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(placement_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

/// Every input of `small`, as the generated `Action::all()` lists them.
pub fn probes() -> Vec<Input> {
    Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect()
}

pub fn start(init: &State) -> Impl {
    Impl(Placement::init(init).expect("start the implementation"))
}

/// The evidence program's hook (`cargo xtask eval`).
pub fn eval() {
    let spec = spec();
    let cover = harness::cover(&spec, MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let make = || start(&init);
    let subject = Subject {
        spec,
        model: MODEL,
        walk_model: MODEL,
        probes: probes(),
        make: &make,
        cover_args: &[],
    };
    harness::eval::run(&subject, &Plan::read(&root()));
}
