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
    fn apply(&mut self, input: &Input) -> Result<(), String> {
        let action = Action::from_step(&input.action, &input.args)?;
        dispatch(&mut self.0, &action)
    }

    fn observe(&self) -> Value {
        serde_json::to_value(self.0.observe()).unwrap()
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    let spec = root().join("specs/paxos/paxos.spock");
    let cover = harness::cover(&spec, "three_acceptors").expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let probes = Action::all()
        .iter()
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
    harness::eval::run(&subject, &Plan::read(&root()));
}
