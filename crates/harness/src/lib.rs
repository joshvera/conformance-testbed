//! The closed loop: `spock check --cover actions` gives a shortest behavior for each action,
//! a driver replays only its inputs (action and arguments) against the implementation and
//! observes the implementation's real state after each step, and `spock trace` checks the
//! observed run against the model. Predicted states are never copied into the observation.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use serde_json::Value;

/// The `spock` binary: `$SPOCK_BIN`, or `spock` on the `PATH`.
pub fn spock() -> PathBuf {
    std::env::var_os("SPOCK_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| "spock".into())
}

/// One step a test drives: an action's name and its arguments after `self`, as the
/// checker's JSON writes them.
#[derive(Clone, Debug)]
pub struct Input {
    pub action: String,
    pub args: Value,
}

/// A shortest behavior of the model that ends with a step of `action`, as inputs only.
#[derive(Clone, Debug)]
pub struct Witness {
    pub action: String,
    pub inputs: Vec<Input>,
}

/// What the checker gave: a witness per reachable action, and the actions no behavior takes.
#[derive(Clone, Debug)]
pub struct Cover {
    /// The model's initial state, which only configures a driver (which acceptors, say);
    /// tests still observe the implementation's own initial state.
    pub init: Value,
    pub witnesses: Vec<Witness>,
    pub unreachable: Vec<String>,
}

/// Runs `spock check --cover actions --json` and keeps each witness's inputs, dropping the
/// states the model predicts.
pub fn cover(spec: &Path, model: &str) -> Result<Cover, String> {
    let out = Command::new(spock())
        .args(["check", "--cover", "actions", "--json", "--model", model])
        .arg(spec)
        .output()
        .map_err(|e| format!("running {}: {e}", spock().display()))?;
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock check printed no JSON ({e}): {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    let coverage = report
        .get("coverage")
        .ok_or_else(|| format!("no coverage in {report}"))?;
    let witnesses = coverage["actions"]
        .as_array()
        .ok_or("coverage.actions is not an array")?
        .iter()
        .map(|w| Witness {
            action: w["action"].as_str().unwrap_or_default().to_string(),
            inputs: w["trace"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|step| {
                    let action = step["action"].as_str()?.to_string();
                    Some(Input {
                        action,
                        args: step["args"].clone(),
                    })
                })
                .collect(),
        })
        .collect();
    let unreachable = coverage["unreachable"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a.as_str().map(str::to_string))
        .collect();
    let init = coverage["actions"][0]["trace"][0]["state"].clone();
    Ok(Cover {
        init,
        witnesses,
        unreachable,
    })
}

/// A run's observations: the initial one, then one after each step.
#[derive(Clone, Debug, Default)]
pub struct Run {
    lines: Vec<Value>,
}

impl Run {
    pub fn new<O: Serialize>(init: &O) -> Run {
        Run {
            lines: vec![serde_json::json!({ "action": null, "args": [], "state": init })],
        }
    }

    pub fn step<O: Serialize>(&mut self, input: &Input, observed: &O) {
        self.lines.push(serde_json::json!({
            "action": input.action, "args": input.args, "state": observed,
        }));
    }

    /// The run as JSON lines, as `spock trace` reads them.
    pub fn jsonl(&self) -> String {
        self.lines.iter().map(|l| format!("{l}\n")).collect()
    }
}

/// The outcome of one witness against the implementation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The model has a behavior matching every observation.
    Pass,
    /// The implementation refused a step the model takes, or its observed run is not a
    /// behavior of the model.
    Fail(String),
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Pass => write!(f, "pass"),
            Verdict::Fail(why) => write!(f, "FAIL: {why}"),
        }
    }
}

/// Runs `spock trace --require-all-fields` on `run`.
pub fn check(spec: &Path, model: &str, run: &Run) -> Result<Verdict, String> {
    let mut child = Command::new(spock())
        .args(["trace", "--require-all-fields", "--model", model])
        .arg(spec)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("running {}: {e}", spock().display()))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(run.jsonl().as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    match out.status.code() {
        Some(0) => Ok(Verdict::Pass),
        Some(12..=16) => Ok(Verdict::Fail(
            String::from_utf8_lossy(&out.stdout).trim().to_string()
                + &String::from_utf8_lossy(&out.stderr),
        )),
        code => Err(format!(
            "spock trace exited {code:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )),
    }
}
