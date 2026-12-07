//! The evidence program's hook (`cargo xtask eval`): replays frozen family witnesses and walks
//! the default tier against three raft-rs nodes as they stand. Ignored: xtask runs it.
//!
//! Every `spock` call runs on the VM (`SPOCK_VM=1`): compiling this spec to machine code takes
//! about a second, which every one of a walk's ~900 probe traces would pay; the VM checks one
//! in 10 to 20 ms. The `--cover` searches pay about 1.5 times as long on the VM, inside the
//! budget each family is measured with.

use std::path::{Path, PathBuf};

use harness::eval::{Family, Plan, Subject};
use harness::{Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Applied, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
struct Impl(RaftRs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError)?;
        Ok(match dispatch(&mut self.0, &action).map_err(|e| harness::DriverError(e.0))? {
            Applied::Took => harness::Applied::Took,
            Applied::Refused(why) => harness::Applied::Refused(why),
            Applied::Unsupported(why) => harness::Applied::Unsupported(why),
        })
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(|e| harness::DriverError(e.0))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError(e.to_string()))
    }

    /// The driver's views (`harness::views`) with `RAFTRS_VIEWS=1`; off by default, so the
    /// pre-registered eval (eval/raftrs/RULE.md) runs as frozen.
    fn views(&self) -> Result<Vec<harness::views::View>, harness::DriverError> {
        if std::env::var("RAFTRS_VIEWS").as_deref() != Ok("1") {
            return Ok(vec![]);
        }
        Ok(self
            .0
            .views()
            .map_err(|e| harness::DriverError(e.0))?
            .into_iter()
            .map(|(name, fields)| harness::views::View { name, fields })
            .collect())
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// `bounded` has more than 10^7 states: each family's search stops at 10^6.
const BUDGET: &[&str] = &["--max-distinct", "1000000"];

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    // SAFETY: set before any thread of this test starts.
    unsafe { std::env::set_var("SPOCK_VM", "1") };
    let spec = root().join("specs/raftrs/raftrs.spock");
    let init: State = initial(&spec);
    let make = || Impl(RaftRs::init(&init).expect("start raft-rs"));
    // The inputs a test chooses; deliver and drop are the network's, enabled exactly when it
    // holds the message, in the model and in the driver (Action::all() leaves them out).
    let probes = Action::all()
        .iter()
        .map(|a| Input { action: a.name().to_string(), args: a.args() })
        .collect();
    let subject = Subject {
        spec,
        model: "wide_bounded",
        walk_model: "wide",
        probes,
        make: &make,
        cover_args: &[
            (Family::Actions, BUDGET),
            (Family::Guards, BUDGET),
            (Family::Conditions, BUDGET),
        ],
    };
    let mut plan = Plan::read(&root());
    // `--cover writes` ran over 30 minutes on 3 cores at 3 GB without passing depth 2 of the
    // clean model (eval/raftrs/RULE.md): raft-rs runs without it.
    plan.families.retain(|f| *f != Family::Writes);
    harness::eval::run(&subject, &plan);
}

fn initial(spec: &Path) -> State {
    let out = std::process::Command::new(harness::spock())
        .args(["walk", "--json", "--steps", "0", "--seed", "0", "--model", "small"])
        .arg(spec)
        .output()
        .expect("spock walk");
    let v: Value = serde_json::from_slice(&out.stdout).expect("walk JSON");
    serde_json::from_value(v["trace"][0]["state"].clone()).expect("an initial state")
}
