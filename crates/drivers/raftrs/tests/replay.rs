//! Replays behaviors the checker generates against three raft-rs nodes and checks what they
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.

mod common;

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Target, Verdict, Witness};
use raftrs_driver::{Instance, RaftRs};

use common::{Impl, probes, root};

/// The model walked: `$RAFTRS_MODEL` (an [`Instance`]'s model), else `wide`.
fn walk_model() -> String {
    std::env::var("RAFTRS_MODEL").unwrap_or_else(|_| "wide".into())
}

fn instance() -> Instance {
    Instance::of_model(&walk_model()).expect("an instance the driver runs")
}

fn spec() -> PathBuf {
    root().join("specs/raftrs/raftrs.spock")
}

/// Seeded random walks of `wide`, strict, every input probed in every state.
#[test]
fn walks_conform_strictly_under_probes() {
    let n: u64 = std::env::var("RAFTRS_WALKS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for seed in 0..n {
        let steps = std::env::var("RAFTRS_STEPS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(60);
        let first: u64 = std::env::var("RAFTRS_SEED0")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let seed = first + seed;
        let inputs = harness::shrink::walk(&spec(), &walk_model(), seed, steps)
            .expect("spock walk")
            .0;
        let w = Witness {
            action: format!("walk {seed}"),
            inputs,
            probe: None,
        };
        let target = Impl(RaftRs::start(instance()).expect("start raft-rs"));
        let verdict = harness::replay(
            &spec(),
            &walk_model(),
            target,
            &w,
            // `RAFTRS_PROBES=0`: the walk alone (its lines and their operations).
            &if std::env::var("RAFTRS_PROBES").as_deref() == Ok("0") {
                vec![]
            } else {
                probes(&walk_model())
            },
            true,
            &mut seen,
        )
        .expect("spock");
        eprintln!(
            "walk {seed}: {} steps  {verdict}  (op lines so far {})",
            w.inputs.len(),
            harness::OP_LINES.load(std::sync::atomic::Ordering::Relaxed)
        );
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
        .args(["types", "--lang", "rust", "--model", "wide_all"])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    let seed: u64 = std::env::var("RAFTRS_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let path = std::env::var("RAFTRS_DUMP").unwrap_or_else(|_| "/tmp/raftrs-walk.jsonl".into());
    let mut inputs = harness::shrink::walk(&spec(), &walk_model(), seed, 60)
        .expect("spock walk")
        .0;
    // RAFTRS_STOP=k keeps the first k inputs; RAFTRS_THEN='{"action":..,"args":[..]}' adds one
    // (a probe to look at).
    if let Some(k) = std::env::var("RAFTRS_STOP")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
    {
        inputs.truncate(k);
    }
    if let Ok(then) = std::env::var("RAFTRS_THEN") {
        inputs.push(serde_json::from_str(&then).expect("RAFTRS_THEN is an input"));
    }
    let mut t = Impl(RaftRs::start(instance()).expect("start raft-rs"));
    let mut run = harness::Run::new(&t.observe().unwrap());
    for (k, i) in inputs.iter().enumerate() {
        eprintln!("step {} {} {}", k + 1, i.action, i.args);
        match t.apply(i).expect("driver") {
            harness::Applied::Took => run.step(i, &t.observe().unwrap()),
            other => eprintln!("{} {}: {other:?}", i.action, i.args),
        }
    }
    std::fs::write(&path, run.jsonl()).unwrap();
}
