//! The controls of `spock check --cover negated-guards` against a model whose guard precedes an
//! effect: the family generates a refusal for `campaign` that `--cover guards` cannot, the
//! implementation that omits the guard fails it, the one that enforces it passes, and the
//! checker reports no case for a guard no state can refuse. (A search that runs out of budget is
//! the hosted `controls` job's, on raft-rs: this model's goals are a step from the start.)
//!
//! Every test needs `$SPOCK_BIN` to be a Vrai spock with `--experimental-negated-guards`, so
//! they are ignored in the quick gate and run by the `controls` job of findings.yml.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use harness::{Applied, DriverError, Input, Kind, Target, Verdict, Witness};
use membership_driver::{Applied as Did, Guard, Membership};
use serde_json::Value;

const MODEL: &str = "m";
const FLAG: &str = "--experimental-negated-guards";

fn spec() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("membership.spock")
}

#[derive(Clone)]
struct Impl(Membership);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        let node = input.args[0]
            .as_u64()
            .ok_or_else(|| DriverError::Broken(format!("a node in {}", input.args)))?
            as usize;
        let did = match input.action.as_str() {
            "State::remove" => self.0.remove(node),
            "State::campaign" => self.0.campaign(node),
            other => {
                return Ok(Applied::Unsupported(format!(
                    "{other} is no input of this model"
                )));
            }
        };
        Ok(match did {
            Did::Took => Applied::Took,
            Did::Refused(why) => Applied::Refused(why.into()),
        })
    }

    fn observe(&self) -> Result<Value, DriverError> {
        Ok(self.0.observe())
    }
}

/// `spock ARGS --json SPEC`: the exit code and the report.
fn spock(model: &str, args: &[&str]) -> (i32, Value) {
    let out = Command::new(harness::spock())
        .args(["check", "--model", model, "--json"])
        .args(args)
        .arg(spec())
        .output()
        .expect("run spock");
    let report = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("no report ({e}): {}", String::from_utf8_lossy(&out.stderr)));
    (out.status.code().unwrap_or(-1), report)
}

/// A fresh directory for the cases of one test.
fn cases(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("membership-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn negated(model: &str, extra: &[&str]) -> (i32, Value) {
    let mut args = vec![FLAG, "--cover", "negated-guards"];
    args.extend_from_slice(extra);
    spock(model, &args)
}

fn goal<'a>(report: &'a Value, action: &str) -> &'a Value {
    report["coverage"]["negated_guards"]
        .as_array()
        .and_then(|goals| goals.iter().find(|g| g["action"] == action))
        .unwrap_or_else(|| panic!("no negated-guard goal for {action} in {report}"))
}

/// The case files the generator wrote: (action of the final input, witness).
fn witnesses(dir: &Path) -> Vec<Witness> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("a cases directory")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| p.file_name().is_some_and(|f| f != "goals.json"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| {
            let case: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            assert_eq!(case["family"], "negated_guard");
            let mut inputs: Vec<Input> = case["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| Input {
                    action: i["action"].as_str().unwrap().into(),
                    args: i["args"].clone(),
                })
                .collect();
            let steps = case["inputs"].as_array().unwrap();
            assert_eq!(steps.last().unwrap()["expect"], "refused", "{path:?}");
            assert!(
                steps[..steps.len() - 1]
                    .iter()
                    .all(|i| i["expect"] == "taken"),
                "{path:?}"
            );
            let probe = inputs.pop().unwrap();
            Witness {
                action: probe.action.clone(),
                inputs,
                probe: Some(probe),
            }
        })
        .collect()
}

fn replay(guard: Guard, w: &Witness) -> Verdict {
    harness::replay(
        &spec(),
        MODEL,
        Impl(Membership::start(guard)),
        w,
        &[],
        true,
        &mut HashSet::new(),
    )
    .expect("a replay")
}

#[test]
#[ignore = "needs a Vrai spock with --experimental-negated-guards in SPOCK_BIN"]
fn the_legacy_guard_family_leaves_out_the_effectful_campaign() {
    let (_, report) = spock(MODEL, &["--cover", "guards"]);
    let goals = report["coverage"]["guards"]
        .as_array()
        .expect("guard goals");
    assert!(
        goals.iter().all(|g| g["action"] != "State::campaign"),
        "the baseline already covers campaign: {goals:?}"
    );
    assert!(
        goals.iter().any(|g| g["action"] == "State::remove"),
        "{goals:?}"
    );
}

#[test]
#[ignore = "needs a Vrai spock with --experimental-negated-guards in SPOCK_BIN"]
fn generated_refusals_pass_the_enforcing_implementation_and_catch_the_one_that_omits_the_guard() {
    let dir = cases("replay");
    let (code, report) = negated(MODEL, &["--cases", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{report}");
    assert_eq!(goal(&report, "State::campaign")["status"], "reached");
    let checked = Command::new(harness::spock())
        .args(["cases", "check"])
        .arg(&dir)
        .status()
        .unwrap();
    assert!(
        checked.success(),
        "the generated cases do not hold on the model"
    );

    let all = witnesses(&dir);
    let campaign: Vec<_> = all
        .iter()
        .filter(|w| w.action == "State::campaign")
        .collect();
    assert_eq!(
        campaign.len(),
        1,
        "one campaign refusal, from a search nobody steered"
    );
    assert!(all.len() >= 2, "the pure remove guard is covered too");

    for w in &all {
        let verdict = replay(Guard::Enforced, w);
        assert!(
            matches!(verdict, Verdict::Pass),
            "the enforcing implementation failed {w:?}: {verdict:?}"
        );
    }
    for w in &all {
        let verdict = replay(Guard::Omitted, w);
        match (w.action.as_str(), verdict) {
            ("State::campaign", Verdict::Fail(f)) => {
                assert_eq!(f.kind, Kind::TookDisabled, "{f:?}");
                assert!(
                    f.probe,
                    "the failure is the generated probe, not the prefix: {f:?}"
                );
            }
            ("State::campaign", other) => panic!("the omitted guard went unnoticed: {other:?}"),
            // `remove` keeps its guard in both implementations.
            (_, Verdict::Pass) => {}
            (action, other) => panic!("{action} should pass on both implementations: {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[ignore = "needs a Vrai spock with --experimental-negated-guards in SPOCK_BIN"]
fn a_guard_no_state_can_refuse_gets_no_case_from_a_complete_search() {
    let dir = cases("unreachable");
    let (code, report) = negated("no_removal", &["--cases", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{report}");
    let goal = goal(&report, "State::campaign");
    assert_eq!(goal["status"], "unreachable", "{goal}");
    assert!(goal.get("probe").is_none_or(Value::is_null), "{goal}");
    let written: Vec<_> = std::fs::read_dir(&dir)
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    assert!(
        written
            .iter()
            .all(|p| p.file_name().is_some_and(|f| f == "goals.json")),
        "a case was fabricated: {written:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
