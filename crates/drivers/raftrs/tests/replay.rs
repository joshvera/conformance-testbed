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
        let steps = std::env::var("RAFTRS_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let first: u64 = std::env::var("RAFTRS_SEED0").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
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
            &if std::env::var("RAFTRS_PROBES").as_deref() == Ok("0") { vec![] } else { probes(&walk_model()) },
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

/// Unaimed walks of `$RAFTRS_MODEL` (wide_persist for issue 56), unchecked: how many restart
/// a node from storage whose commit is below its applied index (R-02's state) or is 0 while
/// it applied something (the state the `restart_commit_zero` fault builds), and how many walks
/// raft-rs then aborts in. A walk stops at its first abort or refusal, and what it took before
/// that is checked strictly with `spock trace`. Prints one REACH line, and fails if fewer than
/// `RAFTRS_REACH_FLOOR` walks (default 0) restarted a node with applied above its commit.
///
/// What unaimed walks reach is mostly the commit 0 / applied 1 shape (a crash that keeps only
/// the durable cut of a node that applied the leader's empty entry), not R-02's aimed shape
/// (stored commit 2, applied 3); both put applied above the commit read back.
#[test]
#[ignore = "hosted reach count"]
fn walks_reach_crash_states() {
    use raftrs_driver::generated::{Action, Node};
    let n: u64 = std::env::var("RAFTRS_WALKS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let first: u64 = std::env::var("RAFTRS_SEED0")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let steps = std::env::var("RAFTRS_STEPS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let floor: u64 = std::env::var("RAFTRS_REACH_FLOOR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let (mut restarts, mut above, mut zero, mut aborts, mut refusals) = (0, 0, 0, 0, 0);
    let (mut walks_above, mut walks_zero, mut conform, mut diverge) = (0, 0, 0, 0);
    for seed in first..first + n {
        let inputs = harness::shrink::walk(&spec(), &walk_model(), seed, steps)
            .expect("spock walk")
            .0;
        let mut t = Impl(RaftRs::start(instance()).expect("start raft-rs"));
        let mut run = harness::Run::new(&t.observe().expect("observe"));
        let (mut hit_above, mut hit_zero) = (false, false);
        for (k, i) in inputs.iter().enumerate() {
            let action = Action::from_step(&i.action, &i.args).expect("a walk input");
            let loaded: Option<(Node, i64)> = match &action {
                Action::Restart { n } => t.0.saved(n).ok().map(|d| (n.clone(), d.commit)),
                Action::Crash { n, k } => t.0.cut(n, *k).map(|d| (n.clone(), d.commit)),
                _ => None,
            };
            if let Some((node, commit)) = &loaded {
                let applied = t.0.observe_applied(node);
                restarts += 1;
                if commit < &applied {
                    above += 1;
                    hit_above = true;
                    eprintln!(
                        "walk {seed} step {}: {} {} loads commit {commit}, applied {applied}",
                        k + 1,
                        i.action,
                        i.args
                    );
                }
                if *commit == 0 && applied > 0 {
                    zero += 1;
                    hit_zero = true;
                }
            }
            let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.apply(i)));
            match applied {
                Ok(Ok(harness::Applied::Took)) => {
                    run.step_ops(i, &t.observe().expect("observe"), t.ops());
                }
                Ok(other) => {
                    refusals += 1;
                    eprintln!(
                        "walk {seed} step {}: {} not taken: {other:?}",
                        k + 1,
                        i.action
                    );
                    break;
                }
                Err(_) => {
                    aborts += 1;
                    eprintln!(
                        "walk {seed} step {}: {} {} aborted",
                        k + 1,
                        i.action,
                        i.args
                    );
                    break;
                }
            }
        }
        match harness::check(&spec(), &walk_model(), &run).expect("spock trace") {
            Verdict::Pass => conform += 1,
            other => {
                diverge += 1;
                eprintln!("walk {seed}: {} steps checked: {other}", run.steps());
            }
        }
        walks_above += hit_above as u64;
        walks_zero += hit_zero as u64;
    }
    println!(
        "REACH {}",
        serde_json::json!({"model": walk_model(), "walks": n, "seed0": first, "steps": steps,
            "restarts": restarts, "applied_above_commit": above, "walks_applied_above_commit": walks_above,
            "commit_zero_after_apply": zero, "walks_commit_zero_after_apply": walks_zero,
            "aborts": aborts, "refusals": refusals, "conform": conform, "diverge": diverge})
    );
    assert_eq!(
        diverge, 0,
        "a walk diverged from the model before any abort"
    );
    assert!(
        walks_above >= floor,
        "{walks_above} walks restarted a node with applied above its commit, below the floor {floor}"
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
