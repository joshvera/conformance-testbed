//! Drives walks for line coverage alone (eval/gapmap knock-out check): the plan's seeds, walks
//! and steps on the spec in `GAP_SPEC` (default: the real one), every probe but those named in
//! `GAP_DROP` tried on a clone in every state, nothing judged. A knock-out spec drops one
//! action from `next`, and `GAP_DROP` drops it from the driver's vocabulary, so the model is
//! narrower than the implementation the way a model that never modelled a feature is.
//! Ignored: eval/gapmap/knockout.py runs it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use harness::eval::{Plan, walk_seed};
use harness::shrink::walk;
use harness::{Applied, Input, Target};
use multipaxos_driver::MultiPaxos;
use multipaxos_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
struct Impl(MultiPaxos);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(
                multipaxos_driver::generated::DriverError
            ))? {
                multipaxos_driver::generated::Applied::Took => harness::Applied::Took,
                multipaxos_driver::generated::Applied::Refused(why) => {
                    harness::Applied::Refused(why)
                }
                multipaxos_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(
            multipaxos_driver::generated::DriverError
        ))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
#[ignore = "eval/gapmap/knockout.py runs it"]
fn coverage() {
    let real = root().join("specs/multipaxos/multipaxos.spock");
    let spec = std::env::var("GAP_SPEC")
        .map(PathBuf::from)
        .unwrap_or(real.clone());
    let drop: Vec<String> = std::env::var("GAP_DROP")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| format!("State::{s}"))
        .collect();
    let init: State = serde_json::from_value(harness::init(&real, "small").expect("spock walk"))
        .expect("an initial state");
    let probes: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .filter(|i| !drop.contains(&i.action))
        .collect();
    let plan = Plan::read(&root());
    for &seed in &plan.seeds {
        let mut seen = HashSet::new();
        for k in 0..plan.walks {
            let inputs = walk(&spec, "small", walk_seed(seed, k), plan.steps)
                .expect("spock walk")
                .0;
            let mut target = Impl(MultiPaxos::init(&init).expect("start"));
            probe(&target, &probes, &mut seen);
            for input in &inputs {
                let applied = target.apply(input).expect("driver");
                assert!(
                    matches!(applied, Applied::Took),
                    "walk {seed}/{k}: {input:?} {applied:?}"
                );
                probe(&target, &probes, &mut seen);
            }
        }
    }
}

fn probe(target: &Impl, probes: &[Input], seen: &mut HashSet<String>) {
    let before = target.observe().expect("observe");
    for input in probes {
        let key = format!("{}|{}|{}", before, input.action, input.args);
        if !seen.insert(key) {
            continue;
        }
        let mut t = target.clone();
        if !matches!(t.apply(input).expect("driver"), Applied::Unsupported(_)) {
            t.observe().expect("observe");
        }
    }
}
