//! What the eval and coverage tests share: raft-rs as a [`Target`], and the walk model's
//! initial state.

use std::path::{Path, PathBuf};

use harness::{Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Applied, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
pub struct Impl(pub RaftRs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(|e| harness::DriverError(e.0))? {
                Applied::Took => harness::Applied::Took,
                Applied::Refused(why) => harness::Applied::Refused(why),
                Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(|e| harness::DriverError(e.0))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError(e.to_string()))
    }
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

pub fn initial(spec: &Path, model: &str) -> State {
    let out = std::process::Command::new(harness::spock())
        .args([
            "walk", "--json", "--steps", "0", "--seed", "0", "--model", model,
        ])
        .arg(spec)
        .output()
        .expect("spock walk");
    let v: Value = serde_json::from_slice(&out.stdout).expect("walk JSON");
    serde_json::from_value(v["trace"][0]["state"].clone()).expect("an initial state")
}
