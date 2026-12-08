//! The pre-registered evaluation (`specs/jobs/PREREG.md`): each subject (the clean worker and
//! each bug of `consensus::jobs::Bug`) in each arm (W waits, W0 waits with no idle
//! certificate, D drives), over the action witnesses and walks. Ignored: run it with
//! `cargo test -p jobs-driver --release --test measure -- --ignored --nocapture`; it prints
//! one JSON line per subject and arm, and `MEASURE_OUT` names a file to write them to too.

use std::collections::HashSet;
use std::path::PathBuf;

use consensus::{jobs, jobs_m, jobs_v2, mutant};
use harness::quiet::{NoCertificate, record};
use harness::{Input, Verdict, Witness};
use jobs_driver::{JOBS, Mode, Queue, Rig};
use serde_json::{Value, json};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/jobs/jobs.spock")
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
    /// A mechanical mutant of `consensus::jobs_m` (`eval/quiescence`), by id.
    M(u32),
}

impl Subject {
    fn name(self) -> String {
        match self {
            Subject::Clean => "clean".into(),
            Subject::V1(bug) => format!("v1 {bug:?}"),
            Subject::V2(bug) => format!("v2 {bug:?}"),
            Subject::M(id) => format!("m{id}"),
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
        Subject::M(_) => replay_with(arm, || jobs_m::Worker::new(seed), run, seen),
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
        Arm::W0 => {
            harness::replay(&spec, model, NoCertificate(rig(Mode::Waits)), w, &probes, true, seen)
        }
        Arm::D => harness::replay(&spec, model, rig(Mode::Drives), w, &probes, true, seen),
    };
    verdict.map_err(|e| e.to_string())
}

/// The runs of one subject: (what, model, witness, worker seed, jobs).
fn runs(witness_seeds: u64, walks: u64) -> Vec<Run> {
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

/// One subject in one arm over `runs`: one result line. A subject with reach instrumentation
/// (`M`, `V2`) also records how many runs executed its deviation, and kills among the rest.
fn tally(arm: Arm, subject: Subject, runs: &[Run], seen: Seen) -> Value {
    let before = harness::quiet::counts();
    let (mut passes, mut other, mut reached, mut unreached_kills) = (0, 0, 0, 0);
    let mut kills: Vec<Value> = vec![];
    // Each run's outcome, in order: a behaviour is the same outcome in every run.
    let mut outcomes: Vec<Value> = vec![];
    let mut shared = HashSet::new();
    for (what, model, w, seed, jobs) in runs {
        if seen == Seen::PerRun {
            shared.clear();
        }
        mutant::set(match subject {
            Subject::M(id) => Some(id),
            _ => None,
        });
        let v = replay(arm, subject, *seed, (model, w, *jobs), &mut shared);
        let reach = mutant::reached();
        mutant::set(None);
        reached += usize::from(reach);
        outcomes.push(match &v {
            Verdict::Fail(f) => serde_json::to_value(&f.kind).unwrap(),
            Verdict::Pass => json!("pass"),
            Verdict::Unsupported { .. } => json!("unsupported"),
        });
        match v {
            Verdict::Pass => passes += 1,
            Verdict::Fail(f) => {
                eprintln!("{} {arm:?} {what}: {f}", subject.name());
                unreached_kills += usize::from(!reach);
                kills.push(json!({"run": what, "kind": serde_json::to_value(&f.kind).unwrap()}));
            }
            Verdict::Unsupported { .. } => other += 1,
        }
    }
    let after = harness::quiet::counts();
    let quiescent = kills.iter().filter(|k| k["kind"] == "quiescent").count();
    let mut line = json!({
        "subject": subject.name(),
        "arm": format!("{arm:?}"),
        "spock": harness::spock_commit(),
        "seen": if seen == Seen::Shared { "shared" } else { "per run" },
        "runs": runs.len(),
        "passes": passes,
        "unsupported": other,
        "failed_runs": kills.len(),
        "quiescent_runs": quiescent,
        "first_kills": kills.iter().take(3).collect::<Vec<_>>(),
        "waits": after.waits - before.waits,
        "idle": after.idle - before.idle,
        "settled": after.settled - before.settled,
        "inconclusive": after.inconclusive - before.inconclusive,
        "busy": after.busy - before.busy,
    });
    if matches!(subject, Subject::M(_) | Subject::V2(_)) {
        line["reached"] = json!(reached);
        line["kills_unreached"] = json!(unreached_kills);
        line["outcomes"] = json!(outcomes);
    }
    line
}

/// Whether a subject's runs in an arm share the probes' seen set.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    PerRun,
    /// As the testbed's replay tests do (`MEASURE_SEEN=shared`).
    Shared,
}

type Run = (String, &'static str, Witness, u64, usize);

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
    let seen = match std::env::var("MEASURE_SEEN").as_deref() {
        Ok("shared") => Seen::Shared,
        _ => Seen::PerRun,
    };
    let runs = runs(20, 20);
    for subject in std::iter::once(Subject::Clean).chain(bugs) {
        for arm in [Arm::W, Arm::W0, Arm::D] {
            record(&tally(arm, subject, &runs, seen));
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
        if let v @ Verdict::Fail(_) =
            replay(Arm::W, Subject::Clean, *seed, run, &mut HashSet::new())
        {
            failed.push(format!("{what}: {v}"));
        }
    }
    let after = harness::quiet::counts();
    record(&json!({
        "subject": "clean",
        "arm": "W",
        "check": "thousand",
        "spock": harness::spock_commit(),
        "runs": runs.len(),
        "failed": failed,
        "waits": after.waits - before.waits,
        "settled": after.settled - before.settled,
        "inconclusive": after.inconclusive - before.inconclusive,
        "busy": after.busy - before.busy,
    }));
}

/// Item 2 and 6 of `eval/quiescence/PREREG.md`: every mechanical mutant of the job queue in
/// arms W and W0, with how many runs reach it.
#[test]
#[ignore = "the pre-registered mechanical-mutant measurement; run by hand"]
fn mechanical() {
    let runs = runs(20, 20);
    let labels =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../eval/quiescence/labels-jobs.json");
    for (id, label) in harness::quiet::labels(&labels) {
        for arm in [Arm::W, Arm::W0] {
            let mut line = tally(arm, Subject::M(id), &runs, Seen::PerRun);
            line["module"] = json!("jobs");
            line["mutant"] = json!(id);
            line["label"] = json!(label);
            record(&line);
        }
    }
}
