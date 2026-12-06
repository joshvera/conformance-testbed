//! Replays behaviors the checker generates against the QuePaxa implementation and checks
//! what it observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Three models: `small` (round 1 to its phase 2), `round_two` (round 2 from round 1's
//! undecided endings: the first leaderless round, which every later round repeats) and
//! `round_two_h3` (the same where a leaderless phase 0 draws priority 1 or 2). A witness of
//! `round_two` starts in its own initial state, so each test starts its implementation there.
//!
//! Tiers: a shortest behavior ending in each action (`--cover actions`); then also one
//! ending where each guard alone is false (`--cover guards`), trying the input it disables;
//! then strictly; then with every input tried after every step; and guards with writes
//! (`--cover writes`), strictly.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use quepaxa_driver::generated::{Action, Driver, Recorder, Request, State, dispatch};
use quepaxa_driver::{RoundTwo, RoundTwoH3, Small};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/quepaxa/quepaxa.spock")
}

#[derive(Clone)]
struct Impl<D>(D);

impl<D: Driver<Error = String> + Clone> Target for Impl<D> {
    fn apply(&mut self, input: &Input) -> Result<(), String> {
        let action = Action::from_step(&input.action, &input.args)?;
        dispatch(&mut self.0, &action)
    }

    fn observe(&self) -> serde_json::Value {
        serde_json::to_value(self.0.observe()).unwrap()
    }
}

/// Inputs to try after every step: each gather with each quorum and draw, and each record a
/// proposer could send up to `last`. `Action::all()` would list every proposal value too.
fn probes(last: i64, draws: i64) -> Vec<Input> {
    let recorders = [Recorder::R1, Recorder::R2, Recorder::R3];
    let mut all = vec![];
    for i in 1..=2 {
        for q in [[0, 1], [0, 2], [1, 2]] {
            for d in 1..=draws {
                let q = q.iter().map(|&k| recorders[k].clone()).collect();
                all.push(Action::Gather { i, q, d });
            }
        }
        for r in &recorders {
            for s in 4..=last {
                for v in [11, 12, 21, 22, 31, 32] {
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

fn run<D: Driver<Error = String> + Clone>(
    model: &str,
    witnesses: &[Witness],
    probes: &[Input],
    strict: bool,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let start: State = serde_json::from_value(w.start.clone()).expect("a start state");
        let target = Impl(D::init(&start).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), model, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<40} {} steps  {verdict}", w.action, w.inputs.len());
        if verdict != Verdict::Pass {
            failed.push(w.action.clone());
        }
    }
    failed
}

fn action_witnesses(model: &str) -> Vec<Witness> {
    let cover = harness::cover(&spec(), model).expect("spock check --cover actions");
    assert!(
        cover.unreachable.is_empty(),
        "unreachable: {:?}",
        cover.unreachable
    );
    cover.witnesses
}

fn guard_witnesses(model: &str) -> Vec<Witness> {
    let mut witnesses = action_witnesses(model);
    witnesses.extend(harness::guards(&spec(), model).expect("spock check --cover guards"));
    witnesses
}

fn write_witnesses(model: &str) -> Vec<Witness> {
    let mut witnesses = guard_witnesses(model);
    witnesses.extend(harness::writes(&spec(), model).expect("spock check --cover writes"));
    witnesses
}

/// Every tier on one model, with `D` its driver.
fn tiers<D: Driver<Error = String> + Clone>(model: &str, last: i64, draws: i64) {
    let actions = action_witnesses(model);
    assert_eq!(actions.len(), 2);
    let mut failed = vec![];
    failed.extend(run::<D>(model, &actions, &[], false));
    let guards = guard_witnesses(model);
    failed.extend(run::<D>(model, &guards, &[], false));
    failed.extend(run::<D>(model, &guards, &[], true));
    failed.extend(run::<D>(model, &guards, &probes(last, draws), true));
    failed.extend(run::<D>(model, &write_witnesses(model), &[], true));
    assert!(failed.is_empty(), "{model} failed: {failed:?}");
}

#[test]
fn round_one_conforms() {
    tiers::<Small>("small", 6, 1);
}

#[test]
fn round_two_conforms() {
    tiers::<RoundTwo>("round_two", 11, 1);
}

#[test]
fn round_two_with_drawn_priorities_conforms() {
    tiers::<RoundTwoH3>("round_two_h3", 11, 2);
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", "round_two_h3"])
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
