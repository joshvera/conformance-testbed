//! The infection audit (`harness::audit`, eval/raftrs/audit.py): drives the default tier's
//! walks and probes, as the eval does, and saves (`AUDIT_MODE=record`, clean code) or compares
//! (`AUDIT_MODE=compare`, a mutant) every event's observation and full internals. Nothing is
//! judged. `record` takes its walks from `spock walk` (`SPOCK_WALK_ARGS` applies);
//! `compare` replays the walks `record` saved. Ignored: audit.py runs it.

//!
//! `AUDIT_MODEL` picks the driver instance (`Instance::of_model`) and the model's probes, as
//! the eval's config matrix does; views follow `RAFTRS_VIEWS=1`, as in the eval.

mod common;

use common::{Impl, probes, root};
use harness::DriverError;
use harness::audit::Internals;
use raftrs_driver::{Instance, RaftRs};

impl Internals for Impl {
    fn internals(&self) -> Result<serde_json::Value, DriverError> {
        self.0.internals().map_err(harness::from_generated!(
            raftrs_driver::generated::DriverError
        ))
    }
}

#[test]
#[ignore = "eval/raftrs/audit.py runs it"]
fn audit() {
    let spec = root().join("specs/raftrs/raftrs.spock");
    let model = std::env::var("AUDIT_MODEL").unwrap_or_else(|_| "wide".into());
    let instance = Instance::of_model(&model).unwrap_or_else(|| panic!("no instance {model}"));
    harness::audit::drive(&spec, &model, &probes(&model), &|_init| {
        Impl(RaftRs::start(instance).expect("start raft-rs"))
    });
}
