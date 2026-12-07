//! Drives the default tier's walks for line coverage alone (eval/raftrs/coverage.py, Gap 4):
//! the plan's seeds, walks and steps, every probe tried on a clone in every state with the
//! eval's per-seed seen set, as `harness::replay` drives them, but nothing is judged. On clean
//! code, where every walk passes, the implementation runs exactly what the eval runs; skipping
//! the ~15 `spock trace` calls per state makes 300-step walks affordable. `coverage.py
//! --judged` checks it against the eval test itself. Ignored: coverage.py runs it.

mod common;

use std::collections::HashSet;

use common::{Impl, initial, root};
use harness::eval::{Plan, walk_seed};
use harness::shrink::walk;
use harness::{Applied, Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Driver, State};

#[test]
#[ignore = "eval/raftrs/coverage.py runs it"]
fn coverage() {
    let spec = root().join("specs/raftrs/raftrs.spock");
    let init: State = initial(&spec);
    let probes: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect();
    let plan = Plan::read(&root());
    for &seed in &plan.seeds {
        let mut seen = HashSet::new();
        for k in 0..plan.walks {
            let inputs = walk(&spec, "small", walk_seed(seed, k), plan.steps).expect("spock walk");
            let mut target = Impl(RaftRs::init(&init).expect("start raft-rs"));
            probe(&target, &probes, &mut seen);
            for input in &inputs {
                let applied = target.apply(input).expect("driver");
                assert!(
                    matches!(applied, Applied::Took),
                    "walk {seed}/{k}: {input:?} {applied:?}"
                );
                probe(&target, &probes, &mut seen);
            }
            eprintln!("seed {seed} walk {k}: {} steps", inputs.len());
        }
    }
}

/// `harness::replay_probing`'s probe loop without its checks: a key it has seen is skipped, as
/// a probe that passed there would pass again.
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
