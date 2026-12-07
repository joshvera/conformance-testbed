//! Replays behaviors the checker generates against the implementation and checks what it
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Two tiers: a shortest behavior ending in each action (`--cover actions`), and the
//! coverage goals of the seek models in the spec, where every input is also probed.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use paxos_driver::Paxos;
use paxos_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

const MODEL: &str = "three_acceptors";

const SEEK: &[&str] = &[
    "seek_promise_blocked",
    "seek_vote_blocked",
    "seek_propose_twice",
    "seek_propose_without_quorum",
    "seek_propose_after_vote",
];

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/paxos/paxos.spock")
}

#[derive(Clone)]
struct Impl(Paxos);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(|e| harness::DriverError(e.0))? {
                paxos_driver::generated::Applied::Took => harness::Applied::Took,
                paxos_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                paxos_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(|e| harness::DriverError(e.0))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError(e.to_string()))
    }
}

/// Every input of `three_acceptors`: each action with each argument its types allow, as the
/// generated `Action::all()` lists them.
fn probes() -> Vec<Input> {
    Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect()
}

fn run(witnesses: &[Witness], init: &State, probes: &[Input], strict: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let target = Impl(Paxos::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), MODEL, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<26} {} steps  {verdict}", w.action, w.inputs.len());
        if let Verdict::Fail(failure) = &verdict {
            eprintln!("  signature: {}", failure.signature());
            failed.push(w.action.clone());
        }
    }
    failed
}

#[test]
fn every_action_witness_conforms() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    assert!(cover.missed.is_empty(), "missed: {:?}", cover.missed);
    assert_eq!(cover.witnesses.len(), 4);
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let failed = run(&cover.witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_coverage_goal_conforms_under_probes() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    for model in SEEK {
        witnesses.push(harness::seek(&spec(), model).expect("a seek model's counterexample"));
    }
    let failed = run(&witnesses, &init, &probes(), false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The goals tier, where a refusal of an input the model enables also fails.
#[test]
fn every_coverage_goal_conforms_strictly() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    for model in SEEK {
        witnesses.push(harness::seek(&spec(), model).expect("a seek model's counterexample"));
    }
    let failed = run(&witnesses, &init, &probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Witnesses `spock check --cover guards` generates: one per action, and one per guard
/// of each action `next` calls, ending where that guard alone is false. Each guard's
/// witness then tries the input its guard disables, and nothing else.
fn guard_witnesses() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    (init, witnesses)
}

#[test]
fn every_guard_witness_conforms() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The generated guard tier, where a refusal of an input the model enables also fails.
#[test]
fn every_guard_witness_conforms_strictly() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// The generated guard tier with every input probed after every step, as the hand-written
/// goals are.
#[test]
fn every_guard_witness_conforms_strictly_under_probes() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

fn write_witnesses() -> (State, Vec<Witness>) {
    let (init, mut witnesses) = guard_witnesses();
    witnesses.extend(harness::writes(&spec(), MODEL).expect("spock check --cover writes"));
    (init, witnesses)
}

#[test]
fn every_write_witness_conforms_strictly() {
    let (init, witnesses) = write_witnesses();
    let failed = run(&witnesses, &init, &[], true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", MODEL])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let checked_in = include_str!("../src/generated.rs");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        checked_in,
        "regenerate src/generated.rs"
    );
}

/// Random walks of `three_ballots` (`spock walk`), each replayed strictly; the first failing
/// walks are shrunk. Run by `cargo xtask shrink`, configured by `cargo xtask shrink`'s flags (see
/// `harness::shrink::Plan::from_env`); also a plain check that walks conform.
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shrink_walks() {
    const WALK_MODEL: &str = "three_ballots";
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let plan = harness::shrink::Plan::from_env();
    let probes = harness::walk_probes(&spec(), MODEL, WALK_MODEL, &probes()).expect("spock types");
    let records =
        harness::shrink::walks(&spec(), WALK_MODEL, &make, &probes, &plan).expect("spock");
    harness::shrink::emit(&records);
}

/// `harness::inputs` lists the generated `Action::all()`, in its order.
#[test]
fn inputs_are_the_generated_list() {
    assert_eq!(
        harness::inputs(&spec(), MODEL).expect("spock types"),
        probes()
    );
}

/// Walks on `three_ballots` are probed with its ballot-2 inputs too, and with nothing else
/// new: 1 phase1a, 3 phase1b, 2 phase2a, and 3 x 2 phase2b of a ballot-2 proposal.
#[test]
fn walk_probes_add_the_third_ballot() {
    let probes = probes();
    let walk = harness::walk_probes(&spec(), MODEL, "three_ballots", &probes).expect("spock types");
    assert_eq!(&walk[..probes.len()], &probes[..]);
    let added = &walk[probes.len()..];
    assert_eq!(added.len(), 12, "{added:?}");
    assert!(
        added.iter().all(|i| i.args.to_string().contains('2')),
        "{added:?}"
    );
    assert!(added.contains(&Input {
        action: "State::phase2a".into(),
        args: serde_json::json!([2, "v1"]),
    }));
    assert_eq!(
        harness::walk_probes(&spec(), MODEL, MODEL, &probes).expect("spock types"),
        probes
    );
}

/// The golden pins (`cargo xtask golden`: one shrunk case per mutant, with its passing input)
/// pass on the correct implementation, and the model still takes their inputs.
#[test]
fn golden_pins_pass() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/paxos");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin paxos`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pins");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Each pin under the plan's `pins` fails with the signature its read records, and its passing
/// input passes: `cargo xtask golden check` runs this under each mutant.
#[test]
#[ignore = "cargo xtask golden runs it"]
fn pinned_cases_show_their_bug() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let make = || Impl(Paxos::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}
