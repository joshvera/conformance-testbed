//! The evidence program's hook (`cargo xtask eval`): replays frozen family witnesses and walks
//! the default tier against the implementation as it stands. Ignored: xtask runs it.

use std::path::{Path, PathBuf};

use harness::eval::{Plan, Subject};
use harness::{Input, Target};
use paxos_driver::Paxos;
use paxos_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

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

/// Whether every acceptor and value an input names is one of `model`'s: `Action::all()` lists
/// the driver's inputs over `three_acceptors`' types, and `one_acceptor_walk` has only `a1` and
/// `v1`.
fn in_model(model: &str, args: &Value) -> bool {
    fn names(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(xs) => xs.iter().for_each(|x| names(x, out)),
            Value::Object(m) => m.values().for_each(|x| names(x, out)),
            _ => {}
        }
    }
    let mut seen = vec![];
    names(args, &mut seen);
    match model {
        "one_acceptor_walk" => seen.iter().all(|n| n == "a1" || n == "v1"),
        _ => true,
    }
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
        .collect();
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
