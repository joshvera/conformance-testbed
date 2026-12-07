//! Replays behaviors the checker generates against three raft-rs nodes and checks what they
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Applied, Driver, State, dispatch};
use serde_json::Value;

const WALK_MODEL: &str = "wide";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/raftrs/raftrs.spock")
}

#[derive(Clone)]
struct Impl(RaftRs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError)?;
        Ok(match dispatch(&mut self.0, &action).map_err(|e| harness::DriverError(e.0))? {
            Applied::Took => harness::Applied::Took,
            Applied::Refused(why) => harness::Applied::Refused(why),
            Applied::Unsupported(why) => harness::Applied::Unsupported(why),
        })
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(|e| harness::DriverError(e.0))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError(e.to_string()))
    }
}

/// The inputs a test chooses (`Action::all()`: campaign, propose, transfer); deliver and drop
/// are the network's, enabled exactly when it holds the message, in the model and the driver.
fn probes() -> Vec<Input> {
    Action::all()
        .iter()
        .map(|a| Input { action: a.name().to_string(), args: a.args() })
        .collect()
}

fn init() -> State {
    let out = std::process::Command::new(harness::spock())
        .args(["walk", "--json", "--steps", "0", "--seed", "0", "--model", WALK_MODEL])
        .arg(spec())
        .output()
        .expect("spock walk");
    let v: Value = serde_json::from_slice(&out.stdout).expect("walk JSON");
    eprintln!("{}", &v.to_string()[..200.min(v.to_string().len())]);
    serde_json::from_value(v["trace"][0]["state"].clone()).expect("an initial state")
}

/// Seeded random walks of `wide`, strict, every input probed in every state.
#[test]
fn walks_conform_strictly_under_probes() {
    let n: u64 = std::env::var("RAFTRS_WALKS").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
    let init = init();
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for seed in 0..n {
        let inputs = harness::shrink::walk(&spec(), WALK_MODEL, seed, 60).expect("spock walk").0;
        let w = Witness { action: format!("walk {seed}"), inputs, probe: None };
        let target = Impl(RaftRs::init(&init).expect("start raft-rs"));
        let verdict = harness::replay(&spec(), WALK_MODEL, target, &w, &probes(), true, &mut seen)
            .expect("spock");
        eprintln!("walk {seed}: {} steps  {verdict}", w.inputs.len());
        if let Verdict::Fail(f) = &verdict {
            eprintln!("  {}", f.detail);
            failed.push(seed);
        }
    }
    assert!(failed.is_empty(), "failed walks: {failed:?}");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", "wide"])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        include_str!("../src/generated.rs"),
        "regenerate src/generated.rs"
    );
}

/// Writes walk `RAFTRS_SEED` (no probes) to `RAFTRS_DUMP` for a look with `spock trace`.
#[test]
#[ignore = "debugging aid"]
fn dump_walk() {
    let seed: u64 = std::env::var("RAFTRS_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let path = std::env::var("RAFTRS_DUMP").unwrap_or_else(|_| "/tmp/raftrs-walk.jsonl".into());
    let init = init();
    let mut inputs = harness::shrink::walk(&spec(), WALK_MODEL, seed, 60).expect("spock walk").0;
    // RAFTRS_STOP=k keeps the first k inputs; RAFTRS_THEN='{"action":..,"args":[..]}' adds one
    // (a probe to look at).
    if let Some(k) = std::env::var("RAFTRS_STOP").ok().and_then(|s| s.parse::<usize>().ok()) {
        inputs.truncate(k);
    }
    if let Ok(then) = std::env::var("RAFTRS_THEN") {
        inputs.push(serde_json::from_str(&then).expect("RAFTRS_THEN is an input"));
    }
    let mut t = Impl(RaftRs::init(&init).expect("start raft-rs"));
    let mut run = harness::Run::new(&t.observe().unwrap());
    for i in &inputs {
        match t.apply(i).expect("driver") {
            harness::Applied::Took => run.step(i, &t.observe().unwrap()),
            other => eprintln!("{} {}: {other:?}", i.action, i.args),
        }
    }
    std::fs::write(&path, run.jsonl()).unwrap();
}
