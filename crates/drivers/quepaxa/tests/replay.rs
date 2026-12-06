//! Replays behaviors the checker generates against the QuePaxa implementation and checks
//! what it observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Tiers: a shortest behavior ending in each action (`--cover actions`); then also one
//! ending where each guard alone is false (`--cover guards`), trying the input it
//! disables; then strictly; then with every input tried after every step.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use quepaxa_driver::QuePaxa;
use quepaxa_driver::generated::{Action, Driver, Recorder, Request, State, dispatch};

const MODEL: &str = "small";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/quepaxa/quepaxa.spock")
}

#[derive(Clone)]
struct Impl(QuePaxa);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<(), String> {
        let action = Action::from_step(&input.action, &input.args)?;
        dispatch(&mut self.0, &action)
    }

    fn observe(&self) -> serde_json::Value {
        serde_json::to_value(self.0.observe()).unwrap()
    }
}

/// Every input of `small`: each action with each argument its types allow.
fn probes() -> Vec<Input> {
    let recorders = [Recorder::R1, Recorder::R2, Recorder::R3];
    let mut all = vec![];
    for i in 1..=2 {
        for q in [[0, 1], [0, 2], [1, 2]] {
            let q = q.iter().map(|&k| recorders[k].clone()).collect();
            all.push(Action::Gather { i, q });
        }
        for r in &recorders {
            for s in 4..=6 {
                for v in [11, 12, 21, 22] {
                    let m = Request {
                        from: i,
                        to: r.clone(),
                        s,
                        v,
                    };
                    all.push(Action::Record { r: r.clone(), m });
                }
            }
        }
    }
    all.iter()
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
        let target = Impl(QuePaxa::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), MODEL, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<40} {} steps  {verdict}", w.action, w.inputs.len());
        if verdict != Verdict::Pass {
            failed.push(w.action.clone());
        }
    }
    failed
}

fn action_witnesses() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    assert!(
        cover.unreachable.is_empty(),
        "unreachable: {:?}",
        cover.unreachable
    );
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    (init, cover.witnesses)
}

fn guard_witnesses() -> (State, Vec<Witness>) {
    let (init, mut witnesses) = action_witnesses();
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    (init, witnesses)
}

#[test]
fn every_action_witness_conforms() {
    let (init, witnesses) = action_witnesses();
    assert_eq!(witnesses.len(), 2);
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_guard_witness_conforms() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_guard_witness_conforms_strictly() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &[], true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn every_guard_witness_conforms_strictly_under_probes() {
    let (init, witnesses) = guard_witnesses();
    let failed = run(&witnesses, &init, &probes(), true);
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
