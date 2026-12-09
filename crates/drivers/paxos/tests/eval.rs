//! The evidence program's hook (`cargo xtask eval`): replays frozen family witnesses and walks
//! the default tier against the implementation as it stands. Ignored: xtask runs it.

use std::path::{Path, PathBuf};

use harness::eval::{Plan, Subject};
use harness::{Input, Target};
use paxos_driver::{Paxos, in_model};
use paxos_driver::generated::{Action, Driver, State, dispatch};
use serde_json::{Value, json};

#[derive(Clone)]
struct Impl(Paxos);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(paxos_driver::generated::DriverError))? {
                paxos_driver::generated::Applied::Took => harness::Applied::Took,
                paxos_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                paxos_driver::generated::Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(paxos_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// `probes` plus ballot 2's inputs for `model`'s acceptors (eval/sizes/PREREG.md, amendment 1,
/// W2): `Action::all()` has the cover model's ballots 0 and 1 only, and the walk models with
/// three ballots take ballot-2 steps that no probe would otherwise try.
fn with_third_ballot(model: &str, mut probes: Vec<Input>) -> Vec<Input> {
    let input = |action: &str, args: Value| Input {
        action: format!("State::{action}"),
        args,
    };
    let mut extra = vec![input("phase1a", json!([2]))];
    for a in ["a1", "a2", "a3", "a4"] {
        extra.push(input("phase1b", json!([a, 2])));
        for v in ["v1", "v2"] {
            extra.push(input("phase2b", json!([a, {"bal": 2, "val": v}])));
        }
    }
    for v in ["v1", "v2"] {
        extra.push(input("phase2a", json!([2, v])));
    }
    probes.extend(extra.into_iter().filter(|i| in_model(model, &i.args)));
    probes
}

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    let spec = root().join("specs/paxos/paxos.spock");
    let plan = Plan::read(&root());
    // Start the implementation from the model the plan checks against (Paxos's second model
    // pair, `one_acceptor_walk`, has one acceptor), else the target's own.
    let model = plan.model.clone().unwrap_or_else(|| "three_acceptors".into());
    let cover = harness::cover(&spec, &model).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let probes = Action::all()
        .iter()
        .filter(|a| in_model(&model, &a.args()))
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect::<Vec<_>>();
    let probes = if std::env::var_os("EVAL_PROBE_THIRD_BALLOT").is_some() {
        with_third_ballot(&model, probes)
    } else {
        probes
    };
    let subject = Subject {
        spec,
        model: "three_acceptors",
        walk_model: "three_ballots",
        probes,
        make: &make,
        cover_args: &[],
    };
    harness::eval::run(&subject, &plan);
}
