//! The infection audit (`harness::audit`, eval/raftrs/audit.py): drives the default tier's
//! walks and probes, as the eval does, and saves (`AUDIT_MODE=record`, clean code) or compares
//! (`AUDIT_MODE=compare`, a mutant) every event's observation and full internals. Nothing is
//! judged. `record` takes its walks from `spock walk` (`SPOCK_WALK_ARGS` applies);
//! `compare` replays the walks `record` saved. Ignored: audit.py runs it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use harness::audit::{Audit, Internals};
use harness::eval::walk_seed;
use harness::shrink::walk;
use harness::views::View;
use harness::{Applied, DriverError, Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

#[derive(Clone)]
struct Impl(RaftRs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(DriverError)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(|e| DriverError(e.0))? {
                raftrs_driver::generated::Applied::Took => Applied::Took,
                raftrs_driver::generated::Applied::Refused(w) => Applied::Refused(w),
                raftrs_driver::generated::Applied::Unsupported(w) => Applied::Unsupported(w),
            },
        )
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let o = self.0.observe().map_err(|e| DriverError(e.0))?;
        serde_json::to_value(o).map_err(|e| DriverError(e.to_string()))
    }

    fn views(&self) -> Result<Vec<View>, DriverError> {
        if std::env::var_os("RAFTRS_NO_VIEWS").is_some() {
            return Ok(vec![]);
        }
        Ok(self
            .0
            .views()
            .map_err(|e| DriverError(e.0))?
            .into_iter()
            .map(|(name, fields)| View { name, fields })
            .collect())
    }
}

impl Internals for Impl {
    fn internals(&self) -> Result<Value, DriverError> {
        self.0.internals().map_err(|e| DriverError(e.0))
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
#[ignore = "eval/raftrs/audit.py runs it"]
fn audit() {
    let mut audit = Audit::from_env()
        .expect("audit")
        .expect("AUDIT_MODE is set");
    let spec = root().join("specs/raftrs/raftrs.spock");
    let model = std::env::var("AUDIT_MODEL").unwrap_or_else(|_| "wide".into());
    let walks: Vec<(String, Vec<Input>)> = if audit.is_record() {
        let (seeds, per, steps) = (
            env_num("AUDIT_SEEDS", 10),
            env_num("AUDIT_WALKS", 10),
            env_num("AUDIT_STEPS", 60),
        );
        let mut out = vec![];
        for seed in 0..seeds {
            for k in 0..per as u32 {
                let (inputs, _) =
                    walk(&spec, &model, walk_seed(seed, k), steps as u32).expect("spock walk");
                let name = format!("{seed}/{k}");
                audit.walk(&name, &inputs).expect("save walk");
                out.push((name, inputs));
            }
        }
        out
    } else {
        Audit::walks()
            .expect("saved walks")
            .into_iter()
            .map(|w| (w.walk, w.inputs))
            .collect()
    };
    let probes: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect();
    // The driver ignores the model's initial state, but `init` takes one: record saves it.
    let init_file = Path::new(&std::env::var("AUDIT_DIR").expect("AUDIT_DIR")).join("init.json");
    if audit.is_record() {
        let out = std::process::Command::new(harness::spock())
            .args([
                "walk", "--json", "--steps", "0", "--seed", "0", "--model", &model,
            ])
            .arg(&spec)
            .output()
            .expect("spock walk");
        let v: Value = serde_json::from_slice(&out.stdout).expect("walk JSON");
        std::fs::write(&init_file, v["trace"][0]["state"].to_string()).expect("save init");
    }
    let init: State =
        serde_json::from_str(&std::fs::read_to_string(&init_file).expect("init.json"))
            .expect("a state");
    let mut seen: HashSet<String> = HashSet::new();
    let mut last_seed = String::new();
    for (w, (name, inputs)) in walks.iter().enumerate() {
        // The eval keeps one seen set per seed.
        let seed = name.split('/').next().unwrap_or_default().to_string();
        if seed != last_seed {
            seen.clear();
            last_seed = seed;
        }
        let mut t = Impl(RaftRs::init(&init).expect("start raft-rs"));
        audit.note((w, 0, None), None, &t).expect("note");
        probe(&mut audit, (w, 0), &t, &probes, &mut seen);
        for (i, input) in inputs.iter().enumerate() {
            let applied = match t.apply(input) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("walk {name} step {}: driver error {e:?}", i + 1);
                    break;
                }
            };
            audit
                .note((w, i + 1, None), Some(&applied), &t)
                .expect("note");
            probe(&mut audit, (w, i + 1), &t, &probes, &mut seen);
        }
    }
    if let Some(report) = audit.finish().expect("finish") {
        let out = std::env::var("AUDIT_OUT").unwrap_or_else(|_| {
            format!(
                "{}/record.json",
                std::env::var("AUDIT_DIR").expect("AUDIT_DIR")
            )
        });
        let mut v = serde_json::to_value(&report).expect("report");
        v["class"] = report.class().into();
        std::fs::write(out, serde_json::to_string_pretty(&v).expect("json")).expect("write report");
    }
}

/// The eval's probe loop: every input from this state on a clone, skipping a state and input
/// this seed has probed before.
fn probe(
    audit: &mut Audit,
    (w, step): (usize, usize),
    t: &Impl,
    probes: &[Input],
    seen: &mut HashSet<String>,
) {
    let Ok(before) = t.observe() else { return };
    for (p, input) in probes.iter().enumerate() {
        if !seen.insert(format!("{}|{}|{}", before, input.action, input.args)) {
            continue;
        }
        let mut c = t.clone();
        match c.apply(input) {
            Ok(a) => audit.note((w, step, Some(p)), Some(&a), &c).expect("note"),
            Err(e) => eprintln!("walk {w} step {step} probe {input:?}: driver error {e:?}"),
        }
    }
}
