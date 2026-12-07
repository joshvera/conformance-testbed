//! Replays the job queue's action witnesses with the worker's own steps waited for (F0009),
//! and checks the quiescence verdict on a worker that never does anything. Needs `spock` with
//! `owes` on the PATH or `$SPOCK_BIN`.

use std::collections::HashSet;
use std::path::PathBuf;

use consensus::jobs::Worker;
use harness::{DriverError, Input, Kind, Target, Verdict, Waited, Witness};
use jobs_driver::{Mode, Rig};
use serde_json::Value;

const MODEL: &str = "small";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/jobs/jobs.spock")
}

fn witnesses() -> Vec<Witness> {
    harness::cover(&spec(), MODEL).expect("spock check --cover actions").witnesses
}

/// Every input a test gives: `enqueue` of each job.
fn probes() -> Vec<Input> {
    jobs_driver::JOBS[..2]
        .iter()
        .map(|j| Input { action: "Jobs::enqueue".into(), args: serde_json::json!([j]) })
        .collect()
}

fn verdicts<T: Target>(make: impl Fn() -> T) -> Vec<(String, Verdict)> {
    let mut seen = HashSet::new();
    witnesses()
        .iter()
        .map(|w| {
            let verdict = harness::replay(&spec(), MODEL, make(), w, &probes(), true, &mut seen)
                .expect("spock");
            eprintln!("{:<16} {verdict}", w.action);
            (w.action.clone(), verdict)
        })
        .collect()
}

#[test]
fn every_witness_conforms_with_the_workers_steps_waited_for() {
    let before = harness::quiet::counts();
    for seed in 0..8 {
        for (action, verdict) in verdicts(|| Rig::new(Worker::new(seed), Mode::Waits)) {
            assert_eq!(verdict, Verdict::Pass, "seed {seed}, {action}");
        }
    }
    // The counts are the process's, which other tests share: only that it waited.
    assert!(harness::quiet::counts().waits > before.waits, "the rig waited");
}

#[test]
fn every_witness_conforms_with_the_workers_steps_forced() {
    for (action, verdict) in verdicts(|| Rig::new(Worker::new(0), Mode::Drives)) {
        assert_eq!(verdict, Verdict::Pass, "{action}");
    }
}

/// A worker that takes jobs and never runs them.
#[derive(Clone)]
struct Dead(Rig);

impl Target for Dead {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, DriverError> {
        self.0.apply(input)
    }
    fn observe(&self) -> Result<Value, DriverError> {
        self.0.observe()
    }
    fn own(&self) -> &'static [&'static str] {
        self.0.own()
    }
    fn wait(&mut self) -> Result<Waited, DriverError> {
        Ok(Waited::Idle)
    }
}

#[test]
fn a_worker_that_never_runs_a_job_is_quiescent() {
    for (action, verdict) in verdicts(|| Dead(Rig::new(Worker::new(0), Mode::Waits))) {
        let Verdict::Fail(failure) = &verdict else {
            panic!("{action}: {verdict}");
        };
        assert_eq!(failure.kind, Kind::Quiescent, "{action}");
        assert_eq!(failure.trigger.action, "Jobs::enqueue", "{action}");
        let owed: Vec<&str> = failure.fields.iter().map(String::as_str).collect();
        assert_eq!(owed, ["Jobs::start"], "{action}");
    }
}

#[test]
fn forced_steps_hide_a_worker_that_never_runs_a_job() {
    // Driven, the dead worker's steps are forced: every witness passes. This is the gap.
    for (action, verdict) in verdicts(|| Dead(Rig::new(Worker::new(0), Mode::Drives))) {
        assert_eq!(verdict, Verdict::Pass, "{action}");
    }
}
