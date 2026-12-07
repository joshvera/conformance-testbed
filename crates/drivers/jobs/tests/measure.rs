//! The pre-registered evaluation (`specs/jobs/PREREG.md`): each subject (the clean worker and
//! each bug of `consensus::jobs::Bug`) in each arm (W waits, W0 waits with no idle
//! certificate, D drives), over the action witnesses and walks. Ignored: run it with
//! `cargo test -p jobs-driver --release --test measure -- --ignored --nocapture`; it prints
//! one JSON line per subject and arm, and `MEASURE_OUT` names a file to write them to too.

use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;

use consensus::{jobs, jobs_v2};
use harness::{Applied, DriverError, Input, Target, Verdict, Waited, Witness};
use jobs_driver::{JOBS, Mode, Queue, Rig};
use serde_json::{Value, json};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/jobs/jobs.spock")
}

/// W0: the rig waits, but says `Elapsed` where it would say `Idle`.
#[derive(Clone)]
struct NoCertificate<W: Queue>(Rig<W>);

impl<W: Queue> Target for NoCertificate<W> {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        self.0.apply(input)
    }
    fn observe(&self) -> Result<Value, DriverError> {
        self.0.observe()
    }
    fn own(&self) -> &'static [&'static str] {
        self.0.own()
    }
    fn wait(&mut self) -> Result<Waited, DriverError> {
        Ok(match self.0.wait()? {
            Waited::Idle => Waited::Elapsed,
            other => other,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    W,
    W0,
    D,
}

/// A worker to measure: the clean one, or one with a bug of a set (`PREREG.md`).
#[derive(Clone, Copy, Debug)]
enum Subject {
    Clean,
    V1(jobs::Bug),
    V2(jobs_v2::Bug),
}

impl Subject {
    fn name(self) -> String {
        match self {
            Subject::Clean => "clean".into(),
            Subject::V1(bug) => format!("v1 {bug:?}"),
            Subject::V2(bug) => format!("v2 {bug:?}"),
        }
    }
}

/// One replay of `w` against `subject` with worker seed `seed` in `arm`.
fn replay(
    arm: Arm,
    subject: Subject,
    seed: u64,
    (model, w, jobs): (&str, &Witness, usize),
    seen: &mut HashSet<String>,
) -> Verdict {
    let run = (model, w, jobs);
    let verdict = match subject {
        Subject::Clean => replay_with(arm, || jobs::Worker::new(seed), run, seen),
        Subject::V1(bug) => replay_with(arm, || jobs::Worker::with_bug(seed, bug), run, seen),
        Subject::V2(bug) => replay_with(arm, || jobs_v2::Worker::with_bug(seed, bug), run, seen),
    };
    verdict.unwrap_or_else(|e| panic!("{arm:?} {} seed {seed} {}: {e}", subject.name(), w.action))
}

fn enqueues(jobs: usize) -> Vec<Input> {
    JOBS[..jobs]
        .iter()
        .map(|j| Input { action: "Jobs::enqueue".into(), args: json!([j]) })
        .collect()
}

fn replay_with<W: Queue>(
    arm: Arm,
    worker: impl Fn() -> W,
    (model, w, jobs): (&str, &Witness, usize),
    seen: &mut HashSet<String>,
) -> Result<Verdict, String> {
    let (spec, probes) = (spec(), enqueues(jobs));
    let rig = |mode| Rig::new(worker(), mode);
    let verdict = match arm {
        Arm::W => harness::replay(&spec, model, rig(Mode::Waits), w, &probes, true, seen),
        Arm::W0 => harness::replay(
            &spec,
            model,
            NoCertificate(rig(Mode::Waits)),
            w,
            &probes,
            true,
            seen,
        ),
        Arm::D => harness::replay(&spec, model, rig(Mode::Drives), w, &probes, true, seen),
    };
    verdict.map_err(|e| e.to_string())
}

/// The runs of one subject: (what, model, witness, worker seed, jobs).
fn runs(witness_seeds: u64, walks: u64) -> Vec<(String, &'static str, Witness, u64, usize)> {
    let cover = harness::cover(&spec(), "small").expect("spock check --cover actions");
    let mut runs = vec![];
    for seed in 0..witness_seeds {
        for w in &cover.witnesses {
            runs.push((format!("{} seed {seed}", w.action), "small", w.clone(), seed, 2));
        }
    }
    for seed in 0..walks {
        let (inputs, _) = harness::shrink::walk(&spec(), "wide", seed, 30).expect("spock walk");
        let w = Witness { action: format!("walk {seed}"), inputs, probe: None };
        runs.push((format!("walk {seed}"), "wide", w, seed, 3));
    }
    runs
}

fn kind(v: &Verdict) -> Value {
    match v {
        Verdict::Fail(f) => serde_json::to_value(&f.kind).unwrap(),
        other => json!(other.to_string()),
    }
}

/// The spock commit the results come from: `$SPOCK_COMMIT`, which the runner sets.
fn spock() -> String {
    std::env::var("SPOCK_COMMIT").unwrap_or_else(|_| "unrecorded".into())
}

fn emit(line: Value) {
    println!("{line}");
    if let Some(path) = std::env::var_os("MEASURE_OUT") {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        writeln!(f, "{line}").unwrap();
    }
}

#[test]
#[ignore = "the pre-registered measurement; run by hand"]
fn measure() {
    // `MEASURE_SET` picks the mutants: v1 (default) or v2.
    let set = std::env::var("MEASURE_SET").unwrap_or_else(|_| "v1".into());
    let bugs: Vec<Subject> = match set.as_str() {
        "v1" => [jobs::Bug::S1, jobs::Bug::S2, jobs::Bug::S3, jobs::Bug::S4, jobs::Bug::L1]
            .into_iter()
            .map(Subject::V1)
            .collect(),
        "v2" => {
            use jobs_v2::Bug::*;
            [LostWakeup, RetryNotArmed, StopsEarly, LostTimer, NeverGivesUp]
                .into_iter()
                .map(Subject::V2)
                .collect()
        }
        other => panic!("no mutant set {other}"),
    };
    let runs = runs(20, 20);
    for subject in std::iter::once(Subject::Clean).chain(bugs) {
        let name = subject.name();
        for arm in [Arm::W, Arm::W0, Arm::D] {
            let before = harness::quiet::counts();
            let mut kills: Vec<Value> = vec![];
            let mut passes = 0;
            let mut other = 0;
            // `MEASURE_SEEN=shared` shares the probes' seen set across a subject's runs in
            // an arm, as the testbed's replay tests do; by default each run has its own.
            let shared = std::env::var("MEASURE_SEEN").is_ok_and(|v| v == "shared");
            let mut seen = HashSet::new();
            for (what, model, w, seed, jobs) in &runs {
                if !shared {
                    seen.clear();
                }
                match replay(arm, subject, *seed, (model, w, *jobs), &mut seen) {
                    Verdict::Pass => passes += 1,
                    v @ Verdict::Fail(_) => {
                        if let Verdict::Fail(f) = &v {
                            eprintln!("{name} {arm:?} {what}: {f}");
                        }
                        kills.push(json!({"run": what, "kind": kind(&v)}))
                    }
                    Verdict::Unsupported { .. } => other += 1,
                }
            }
            let after = harness::quiet::counts();
            let quiescent = kills.iter().filter(|k| k["kind"] == "quiescent").count();
            emit(json!({
                "subject": name,
                "arm": format!("{arm:?}"),
                "spock": spock(),
                "seen": if shared { "shared" } else { "per run" },
                "runs": runs.len(),
                "passes": passes,
                "unsupported": other,
                "failed_runs": kills.len(),
                "quiescent_runs": quiescent,
                "first_kills": kills.iter().take(3).collect::<Vec<_>>(),
                "waits": after.waits - before.waits,
                "settled": after.settled - before.settled,
                "inconclusive": after.inconclusive - before.inconclusive,
                "busy": after.busy - before.busy,
            }));
        }
    }
}

#[test]
#[ignore = "the pre-registered clean check; run by hand"]
fn clean_thousand() {
    let runs = runs(100, 500);
    let before = harness::quiet::counts();
    let mut failed = vec![];
    for (what, model, w, seed, jobs) in &runs {
        let run = (*model, w, *jobs);
        if let v @ Verdict::Fail(_) = replay(Arm::W, Subject::Clean, *seed, run, &mut HashSet::new())
        {
            failed.push(format!("{what}: {v}"));
        }
    }
    let after = harness::quiet::counts();
    emit(json!({
        "subject": "clean",
        "arm": "W",
        "check": "thousand",
        "spock": spock(),
        "runs": runs.len(),
        "failed": failed,
        "waits": after.waits - before.waits,
        "settled": after.settled - before.settled,
        "inconclusive": after.inconclusive - before.inconclusive,
        "busy": after.busy - before.busy,
    }));
}
