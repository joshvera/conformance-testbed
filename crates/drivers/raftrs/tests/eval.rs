//! The evidence program's hook (`cargo xtask eval`): replays frozen family witnesses and walks
//! the default tier against three raft-rs nodes as they stand. Ignored: xtask runs it.
//!
//! Every `spock` call runs on the VM (`SPOCK_VM=1`): compiling this spec to machine code takes
//! about a second, which every one of a walk's ~900 probe traces would pay; the VM checks one
//! in 10 to 20 ms. The `--cover` searches pay about 1.5 times as long on the VM, inside the
//! budget each family is measured with.

mod common;

use common::{Impl, probes, root};
use harness::eval::{Family, Plan, Subject};
use raftrs_driver::{Instance, RaftRs};

/// `bounded` has more than 10^7 states: each family's search stops at 10^6.
const BUDGET: &[&str] = &["--max-distinct", "1000000"];

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    // SAFETY: set before any thread of this test starts.
    unsafe { std::env::set_var("SPOCK_VM", "1") };
    let spec = root().join("specs/raftrs/raftrs.spock");
    let mut plan = Plan::read(&root());
    // `--cover writes` ran over 30 minutes on 3 cores at 3 GB without passing depth 2 of the
    // clean model (eval/raftrs/RULE.md): raft-rs runs without it.
    plan.families.retain(|f| *f != Family::Writes);
    // `RAFTRS_MODELS=a,b,...`: the config matrix (eval/raftrs/WIDTH.md). The default tier's
    // seeds go to the instances in turn (seed i to instance i mod k), so the matrix walks as
    // many walks as one instance would; families, frozen from `wide_bounded`, don't run.
    let models: Vec<String> = std::env::var("RAFTRS_MODELS")
        .map(|m| m.split(',').map(str::to_string).collect())
        .unwrap_or_else(|_| vec!["wide".into()]);
    if models.len() > 1 || models[0] != "wide" {
        plan.families.clear();
    }
    let k = models.len();
    // `RAFTRS_ALL_SEEDS=1`: every instance walks every seed, so each has the budget one
    // instance alone would (k times the walks; eval/raftrs/results/audit-matrix).
    let all_seeds = std::env::var("RAFTRS_ALL_SEEDS").as_deref() == Ok("1");
    for (i, model) in models.iter().enumerate() {
        let instance = Instance::of_model(model).unwrap_or_else(|| panic!("no instance {model}"));
        let make = || Impl(RaftRs::start(instance).expect("start raft-rs"));
        let probes = probes(model);
        let subject = Subject {
            spec: spec.clone(),
            model: "wide_bounded",
            walk_model: model,
            probes,
            make: &make,
            cover_args: &[
                (Family::Actions, BUDGET),
                (Family::Guards, BUDGET),
                (Family::Conditions, BUDGET),
            ],
        };
        let mine = Plan {
            seeds: plan
                .seeds
                .iter()
                .enumerate()
                .filter(|(j, _)| all_seeds || j % k == i)
                .map(|(_, s)| *s)
                .collect(),
            ..plan.clone()
        };
        harness::eval::run(&subject, &mine);
    }
}
