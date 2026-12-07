//! The evidence program's hook (`cargo xtask eval`): replays frozen family witnesses and walks
//! the default tier against three raft-rs nodes as they stand. Ignored: xtask runs it.
//!
//! Every `spock` call runs on the VM (`SPOCK_VM=1`): compiling this spec to machine code takes
//! about a second, which every one of a walk's ~900 probe traces would pay; the VM checks one
//! in 10 to 20 ms. The `--cover` searches pay about 1.5 times as long on the VM, inside the
//! budget each family is measured with.

mod common;

use common::{Impl, initial, root};
use harness::Input;
use harness::eval::{Family, Plan, Subject};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Driver, State};

/// `bounded` has more than 10^7 states: each family's search stops at 10^6.
const BUDGET: &[&str] = &["--max-distinct", "1000000"];

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    // SAFETY: set before any thread of this test starts.
    unsafe { std::env::set_var("SPOCK_VM", "1") };
    let spec = root().join("specs/raftrs/raftrs.spock");
    let init: State = initial(&spec, "wide");
    let make = || Impl(RaftRs::init(&init).expect("start raft-rs"));
    // The inputs a test chooses; deliver and drop are the network's, enabled exactly when it
    // holds the message, in the model and in the driver (Action::all() leaves them out).
    let probes = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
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
