//! The infection audit (`harness::audit`, eval/raftrs/audit.py --target kvs): the default
//! tier's walks and probes, saved on the clean code or compared on a mutant. Ignored.

use std::path::Path;

use harness::audit::Internals;
use harness::{Applied, DriverError, Input, Target};
use kvs_driver::Kvs;
use kvs_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
struct Impl(Kvs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(DriverError::Broken)?;
        Ok(match dispatch(&mut self.0, &action).map_err(harness::from_generated!(kvs_driver::generated::DriverError))? {
            kvs_driver::generated::Applied::Took => Applied::Took,
            kvs_driver::generated::Applied::Refused(w) => Applied::Refused(w),
            kvs_driver::generated::Applied::Unsupported(w) => Applied::Unsupported(w),
        })
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let o = self.0.observe().map_err(harness::from_generated!(kvs_driver::generated::DriverError))?;
        serde_json::to_value(o).map_err(|e| DriverError::Broken(e.to_string()))
    }
}

impl Internals for Impl {
    fn internals(&self) -> Result<Value, DriverError> {
        Ok(self.0.internals())
    }
}

#[test]
#[ignore = "eval/raftrs/audit.py --target kvs runs it"]
fn audit() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../specs/kvs/kvs.spock");
    let probes: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input { action: a.name().to_string(), args: a.args() })
        .collect();
    harness::audit::drive(&spec, "small", &probes, &|init| {
        let state: State = serde_json::from_value(init.clone()).expect("a state");
        Impl(Kvs::init(&state).expect("start the implementation"))
    });
}
