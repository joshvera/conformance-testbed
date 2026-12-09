//! Replays seeded walks of `specs/redb/redb.spock` against redb and checks each line, with
//! the `Disk.io` operations the driver recorded, with `spock trace`. Needs the F0014 Spock
//! (`$SPOCK_BIN`). Knobs: `REDB_MODEL` (walk), `REDB_WALKS`, `REDB_SEED0`, `REDB_STEPS`,
//! `REDB_FAULT` (a name from `redb_driver::fault::Fault`), `REDB_CHECK=0`, `REDB_OPS=0` (see
//! `walks_conform`), `REDB_TRACE` (print each step's operations), `REDB_DUMP` (print a failed
//! walk's lines).

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use harness::{Input, Run, Target};
use redb_driver::Redb;
use redb_driver::generated::{Action, Applied, Driver, DriverError, dispatch};
use serde_json::Value;

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/redb/redb.spock")
}

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn model() -> String {
    env("REDB_MODEL", "walk".to_string())
}

#[derive(Clone)]
struct Impl(Redb);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(DriverError))? {
                Applied::Took => harness::Applied::Took,
                Applied::Refused(why) => harness::Applied::Refused(why),
                Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let o = self
            .0
            .observe()
            .map_err(harness::from_generated!(DriverError))?;
        serde_json::to_value(o).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }

    fn ops(&self) -> Option<Value> {
        Some(self.0.ops())
    }
}

/// A seeded input for a database that is up or down: what the model enables in every state
/// with that `up`, so the walk never asks for a step the model could refuse (a walk from
/// `spock walk` fixes a crash point the implementation may not reach). `at` is past the end
/// of the action three times in four.
fn pick(rng: &mut u64, up: bool, check: bool) -> Action {
    let mut next = |n: u64| {
        *rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*rng >> 33) % n
    };
    let at = if next(4) == 0 { next(16) as i64 } else { 15 };
    if !up {
        return Action::Reopen { at };
    }
    let (a, b) = (next(3) as i64, next(3) as i64);
    match next(20) {
        0..=13 => Action::Commit {
            a,
            b,
            durable: next(4) != 0,
            two_phase: next(2) == 0,
            at,
        },
        14..=16 => Action::Abort { a, b, at },
        _ if check => Action::Check { at },
        _ => Action::Commit {
            a,
            b,
            durable: true,
            two_phase: false,
            at,
        },
    }
}

/// Seeded walks: each line's state and `Disk.io` operations, checked by `spock trace`.
#[test]
fn walks_conform() {
    let (n, first, steps) = (
        env("REDB_WALKS", 3u64),
        env("REDB_SEED0", 0u64),
        env("REDB_STEPS", 40usize),
    );
    // `REDB_CHECK=0`: no `check` steps. `REDB_OPS=0`: lines without their operations (only
    // what the database shows is checked; the handler's choices are left open).
    let checks = std::env::var("REDB_CHECK").as_deref() != Ok("0");
    let with_ops = std::env::var("REDB_OPS").as_deref() != Ok("0");
    let mut failed = vec![];
    for seed in first..first + n {
        let mut target = Impl(Redb::start(seed).expect("start redb"));
        let mut run = Run::new(&target.observe().expect("observe"));
        let mut rng = seed ^ 0x5DEE_CE66;
        let mut refused = None;
        let (mut ops, mut busy, mut lost) = (0, 0, 0);
        for _ in 0..steps {
            let up = match target.0.observe() {
                Ok(o) => o.up == Some(true),
                Err(e) => {
                    refused = Some(format!("observe: {e:?}"));
                    break;
                }
            };
            let action = pick(&mut rng, up, checks);
            let input = Input {
                action: action.name().to_string(),
                args: action.args(),
            };
            match target.apply(&input) {
                Ok(harness::Applied::Took) => {}
                other => {
                    refused = Some(format!("{} {}: {other:?}", input.action, input.args));
                    break;
                }
            }
            if std::env::var("REDB_TRACE").is_ok() {
                eprintln!("{} {} {}", input.action, input.args, target.0.ops());
            }
            let these = target.0.ops();
            let these = these.as_array().expect("ops are a list");
            ops += these.len();
            busy += usize::from(!these.is_empty());
            lost += usize::from(these.iter().any(|o| o["args"][1] == true));
            let observed = match target.observe() {
                Ok(o) => o,
                Err(e) => {
                    refused = Some(format!("observe after {}: {e:?}", input.action));
                    break;
                }
            };
            run.step_ops(&input, &observed, target.ops().filter(|_| with_ops));
        }
        // A walk redb stopped (it refused a step, or panicked reading) is still checked up to
        // there, and the reads of the step it stopped in by an audit line: a read that returned
        // what the disk does not hold leaves the model.
        if refused.is_some() && with_ops {
            let audit = Input {
                action: Action::Audit.name().to_string(),
                args: Action::Audit.args(),
            };
            if let Ok(harness::Applied::Took) = target.apply(&audit) {
                run.step_ops(&audit, &serde_json::json!({}), target.ops());
            }
        }
        let traced = harness::check(&spec(), &model(), &run)
            .expect("spock trace")
            .to_string();
        let verdict = match &refused {
            Some(why) if traced == "pass" => format!("FAIL: refused {why}"),
            Some(why) => format!("{traced} (then refused {why})"),
            None => traced,
        };
        eprintln!(
            "walk {seed}: {} steps  {verdict}  (op lines so far {}; ops {ops}, lines with ops {busy}, power losses {lost})",
            run.steps(),
            harness::OP_LINES.load(Ordering::Relaxed)
        );
        if verdict != "pass" {
            if std::env::var("REDB_DUMP").is_ok() {
                eprintln!("{}", run.jsonl());
            }
            failed.push(seed);
        }
    }
    assert!(failed.is_empty(), "failed walks: {failed:?}");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", "walk"])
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
