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
use serde_json::{Value, json};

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
    fn apply(&mut self, input: &Input) -> Result<(), String> {
        let action = Action::from_step(&input.action, &input.args)?;
        dispatch(&mut self.0, &action)
    }

    fn observe(&self) -> Value {
        serde_json::to_value(self.0.observe()).unwrap()
    }
}

/// Every input of `three_acceptors`: each action with each argument its types allow.
fn probes() -> Vec<Input> {
    let (acceptors, values, ballots) = (["a1", "a2", "a3"], ["v1", "v2"], [0, 1]);
    let input = |action: &str, args: Value| Input {
        action: format!("State::{action}"),
        args,
    };
    let mut all = vec![];
    for b in ballots {
        all.push(input("phase1a", json!([b])));
        for a in acceptors {
            all.push(input("phase1b", json!([a, b])));
        }
        for v in values {
            all.push(input("phase2a", json!([b, v])));
            for a in acceptors {
                all.push(input("phase2b", json!([a, {"bal": b, "val": v}])));
            }
        }
    }
    all
}

fn run(witnesses: &[Witness], init: &State, probes: &[Input], strict: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let target = Impl(Paxos::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), MODEL, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<26} {} steps  {verdict}", w.action, w.inputs.len());
        if verdict != Verdict::Pass {
            failed.push(w.action.clone());
        }
    }
    failed
}

#[test]
fn every_action_witness_conforms() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    assert!(
        cover.unreachable.is_empty(),
        "unreachable: {:?}",
        cover.unreachable
    );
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

/// Witnesses `spock check --cover requires` generates: one per action, and one per guard
/// of each action `next` calls, ending where that guard alone is false. Each guard's
/// witness then tries the input its guard disables, and nothing else.
fn guard_witnesses() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut witnesses = cover.witnesses;
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover requires"));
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

/// The random-prefix tier: for each seed, the guard tier's witnesses, each a seeded random
/// walk then a shortest suffix to its goal (`--walk-seed`). `WALK_SEEDS` seeds (default
/// 10) of `WALK_STEPS` steps (default 8); `WALK_GUARDS=0` keeps only the actions'
/// witnesses. Runs every seed, then fails naming the seeds that failed.
fn walk_tier(strict: bool) {
    let env = |name: &str, default: u64| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let (seeds, steps) = (env("WALK_SEEDS", 10), env("WALK_STEPS", 8) as u32);
    let with_guards = env("WALK_GUARDS", 1) != 0;
    let mut failing = vec![];
    for seed in 1..=seeds {
        let started = std::time::Instant::now();
        let extra = harness::walk_args(seed, steps);
        let cover = harness::cover_with(&spec(), MODEL, &extra).expect("spock check --cover actions");
        let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
        let mut witnesses = cover.witnesses;
        if with_guards {
            witnesses.extend(
                harness::guards_with(&spec(), MODEL, &extra).expect("spock check --cover requires"),
            );
        }
        let generated = started.elapsed();
        let failed = run(&witnesses, &init, &[], strict);
        eprintln!(
            "seed {seed}: {} witnesses, {} steps, generated in {:.2?}, total {:.2?}",
            witnesses.len(),
            witnesses.iter().map(|w| w.inputs.len()).sum::<usize>(),
            generated,
            started.elapsed()
        );
        if !failed.is_empty() {
            eprintln!("seed {seed} caught by {failed:?}");
            failing.push(seed);
        }
    }
    let list: Vec<String> = failing.iter().map(u64::to_string).collect();
    eprintln!("failing seeds: [{}] of {seeds}", list.join(","));
    assert!(failing.is_empty(), "steps {steps}: seeds {failing:?} failed");
}

#[test]
fn every_walk_witness_conforms() {
    walk_tier(false);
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
