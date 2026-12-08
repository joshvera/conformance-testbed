//! What the hints tests share: the implementation as a harness target, generic over the
//! store, and the model's inputs.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use harness::eval::{Plan, Subject};
use harness::{Input, Target};
use hints_driver::generated::{Action, Applied, Driver, State, dispatch};
use hints_driver::{Hints, Store};
use serde_json::Value;

pub const MODEL: &str = "small";

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

pub fn spec() -> PathBuf {
    root().join("specs/hints/hints.spock")
}

#[derive(Clone)]
pub struct Impl<S: Store>(pub Hints<S>);

impl<S: Store> Target for Impl<S> {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(hints_driver::generated::DriverError))? {
                Applied::Took => harness::Applied::Took,
                Applied::Refused(why) => harness::Applied::Refused(why),
                Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(hints_driver::generated::DriverError))?;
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

pub fn start<S: Store>(init: &State) -> Impl<S> {
    Impl(Hints::<S>::init(init).expect("start the implementation"))
}

/// The evidence program's hook for store `S` (`cargo xtask eval`).
pub fn eval<S: Store>() {
    let spec = spec();
    let cover = harness::cover(&spec, MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let make = || start::<S>(&init);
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
