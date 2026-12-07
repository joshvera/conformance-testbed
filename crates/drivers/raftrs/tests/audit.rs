//! The infection audit (`harness::audit`, eval/raftrs/audit.py): drives the default tier's
//! walks and probes, as the eval does, and saves (`AUDIT_MODE=record`, clean code) or compares
//! (`AUDIT_MODE=compare`, a mutant) every event's observation and full internals. Nothing is
//! judged. `record` takes its walks from `spock walk` (`SPOCK_WALK_ARGS` applies);
//! `compare` replays the walks `record` saved. Ignored: audit.py runs it.

use std::path::Path;

use harness::audit::Internals;
use harness::views::View;
use harness::{Applied, DriverError, Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
struct Impl(RaftRs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(raftrs_driver::generated::DriverError))? {
                raftrs_driver::generated::Applied::Took => Applied::Took,
                raftrs_driver::generated::Applied::Refused(w) => Applied::Refused(w),
                raftrs_driver::generated::Applied::Unsupported(w) => Applied::Unsupported(w),
            },
        )
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let o = self.0.observe().map_err(harness::from_generated!(raftrs_driver::generated::DriverError))?;
        serde_json::to_value(o).map_err(|e| DriverError::Broken(e.to_string()))
    }

    fn views(&self) -> Result<Vec<View>, DriverError> {
        if std::env::var_os("RAFTRS_NO_VIEWS").is_some() {
            return Ok(vec![]);
        }
        Ok(self
            .0
            .views()
            .map_err(harness::from_generated!(raftrs_driver::generated::DriverError))?
            .into_iter()
            .map(|(name, fields)| View { name, fields })
            .collect())
    }
}

impl Internals for Impl {
    fn internals(&self) -> Result<Value, DriverError> {
        self.0.internals().map_err(harness::from_generated!(raftrs_driver::generated::DriverError))
    }
}

#[test]
#[ignore = "eval/raftrs/audit.py runs it"]
fn audit() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../specs/raftrs/raftrs.spock");
    let probes: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input { action: a.name().to_string(), args: a.args() })
        .collect();
    harness::audit::drive(&spec, "wide", &probes, &|init| {
        let state: State = serde_json::from_value(init.clone()).expect("a state");
        Impl(RaftRs::init(&state).expect("start raft-rs"))
    });
}
