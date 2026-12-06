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
    /// An input the model disables after the last step, which the replay also tries there.
    pub probe: Option<Input>,
    /// The state the witness starts in, as the model writes it. A model with one initial
    /// state starts every witness there; one with several (QuePaxa's round 2) needs each
    /// test to start its implementation here.
    pub start: Value,
}

/// What the checker gave: a witness per reachable action, and the actions no behavior takes.
#[derive(Clone, Debug)]
pub struct Cover {
    /// The model's initial state, which only configures a driver (which acceptors, say);
    /// tests still observe the implementation's own initial state.
    pub init: Value,
    pub witnesses: Vec<Witness>,
    pub unreachable: Vec<String>,
    /// The model's hidden actions, or `None` from a `spock` too old to report them.
    pub hidden: Option<Vec<String>>,
}

/// Runs `spock check` with `args` and `--json` on `spec`. The report is cached under the
/// system's temporary directory by the binary, the spec's text and the arguments, as seeded
/// bugs change the implementation and never the model.
fn check_json(spec: &Path, args: &[&str]) -> Result<Value, String> {
    use std::hash::{Hash, Hasher};
    let text = std::fs::read(spec).map_err(|e| format!("reading {}: {e}", spec.display()))?;
    let binary = std::fs::metadata(spock()).and_then(|m| m.modified()).ok();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (spock(), binary, &text, args).hash(&mut h);
    let cache = std::env::temp_dir().join(format!("spock-check-{:016x}.json", h.finish()));
    if let Ok(cached) = std::fs::read(&cache)
        && let Ok(report) = serde_json::from_slice(&cached)
    {
        return Ok(report);
    }
    let out = Command::new(spock())
        .arg("check")
        .args(args)
        .arg("--json")
        .arg(spec)
        .output()
        .map_err(|e| format!("running {}: {e}", spock().display()))?;
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock check printed no JSON ({e}): {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    let _ = std::fs::write(&cache, &out.stdout);
    Ok(report)
}

/// Runs `spock check --cover actions --json` and keeps each witness's inputs, dropping the
/// states the model predicts.
pub fn cover(spec: &Path, model: &str) -> Result<Cover, String> {
    let report = check_json(spec, &["--cover", "actions", "--model", model])?;
    let coverage = report
        .get("coverage")
        .ok_or_else(|| format!("no coverage in {report}"))?;
    let witnesses = coverage["actions"]
        .as_array()
        .ok_or("coverage.actions is not an array")?
        .iter()
        .map(|w| Witness {
            action: w["action"].as_str().unwrap_or_default().to_string(),
            start: w["trace"][0]["state"].clone(),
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
            probe: None,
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
        hidden: coverage
            .get("hidden")
            .and_then(Value::as_array)
            .map(|names| {
                names
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_string))
                    .collect()
            }),
    })
}

/// Runs a seek model (one whose invariant is a trap, a coverage goal) and keeps the inputs
/// of its counterexample: a shortest behavior reaching the goal.
pub fn seek(spec: &Path, model: &str) -> Result<Witness, String> {
    let report = check_json(spec, &["--model", model])?;
    let trace = report["trace"]
        .as_array()
        .ok_or_else(|| format!("{model} reached no goal: {}", report["outcome"]))?;
    Ok(Witness {
        action: model.to_string(),
        start: trace.first().map(|step| step["state"].clone()).unwrap_or_default(),
        inputs: trace
            .iter()
            .filter_map(|step| {
                let action = step["action"].as_str()?.to_string();
                Some(Input {
                    action,
                    args: step["args"].clone(),
                })
            })
            .collect(),
        probe: None,
    })
}

/// Runs `spock check --cover guards --json`: for each guard of an action `next` calls, a
/// behavior to a state where that guard alone is false, and the input it then disables.
/// Guards no call of `next` can make false alone are left out.
pub fn guards(spec: &Path, model: &str) -> Result<Vec<Witness>, String> {
    let report = check_json(spec, &["--cover", "guards", "--model", model])?;
    let input = |step: &Value| {
        Some(Input {
            action: step["action"].as_str()?.to_string(),
            args: step["args"].clone(),
        })
    };
    Ok(report["coverage"]["guards"]
        .as_array()
        .ok_or_else(|| format!("no coverage.guards in {report}"))?
        .iter()
        .filter(|g| g["status"] == "reached")
        .map(|g| Witness {
            action: format!(
                "{}#{}{}",
                g["action"].as_str().unwrap_or_default(),
                g["require"],
                g["part"]
                    .as_u64()
                    .map(|p| format!(".{p}"))
                    .unwrap_or_default()
            ),
            start: g["trace"][0]["state"].clone(),
            inputs: g["trace"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(input)
                .collect(),
            probe: input(&g["probe"]),
        })
        .collect())
}

/// Runs `spock check --cover writes --json`: for each wrong version of what an action
/// writes, a behavior to a state where the action takes an input and the wrong version would
/// write something else, ending in that input. Mutants no reachable state tells apart from
/// the model are left out.
pub fn writes(spec: &Path, model: &str) -> Result<Vec<Witness>, String> {
    writes_within(spec, model, None)
}

/// [`writes`], stopping the search after `max_distinct` states: for models too big to
/// search whole, where goals past the budget are left out.
pub fn writes_within(
    spec: &Path,
    model: &str,
    max_distinct: Option<u64>,
) -> Result<Vec<Witness>, String> {
    let budget = max_distinct.map(|n| n.to_string());
    let mut args = vec!["--cover", "writes", "--model", model];
    if let Some(n) = &budget {
        args.extend(["--max-distinct", n.as_str()]);
    }
    let report = check_json(spec, &args)?;
    let input = |step: &Value| {
        Some(Input {
            action: step["action"].as_str()?.to_string(),
            args: step["args"].clone(),
        })
    };
    Ok(report["coverage"]["writes"]
        .as_array()
        .ok_or_else(|| format!("no coverage.writes in {report}"))?
        .iter()
        .filter(|w| w["status"] == "reached")
        .map(|w| Witness {
            action: format!(
                "{}!{}",
                w["action"].as_str().unwrap_or_default(),
                w["mutant"]
            ),
            start: w["trace"][0]["state"].clone(),
            inputs: w["trace"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(input)
                .chain(input(&w["input"]))
                .collect(),
            probe: None,
        })
        .collect())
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

/// How a test drives an implementation: start it, apply one input (an error is a refusal),
/// and observe its state as the trace's JSON.
pub trait Target: Clone {
    fn apply(&mut self, input: &Input) -> Result<(), String>;
    fn observe(&self) -> Value;
}

/// Strict mode reads a trace line that names a refused input and still matches as "the model
/// enables this input here". That holds only when every step is observed: with hidden actions
/// a match means "enabled in some state the run could be in", too weak to fail a test on. So
/// strict mode refuses to run on a model with hidden actions, or when `spock` can't say.
pub fn strict_allowed(spec: &Path, model: &str) -> Result<(), String> {
    // The hidden actions are the model's, not the search's: a search of one state lists
    // them, which a model too big to search whole (three ballots) needs.
    let report = check_json(
        spec,
        &[
            "--cover",
            "actions",
            "--max-distinct",
            "1",
            "--model",
            model,
        ],
    )?;
    let hidden = report["coverage"]
        .get("hidden")
        .and_then(Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(|n| n.as_str().map(str::to_string))
                .collect::<Vec<_>>()
        });
    match hidden {
        None => Err(format!(
            "strict mode needs `spock check --cover actions` to list the model's hidden \
             actions, and {} doesn't; use a newer test-generation build",
            spock().display()
        )),
        Some(hidden) if !hidden.is_empty() => Err(format!(
            "strict mode is exact only for fully observed runs, and model {model} hides {}",
            hidden.join(", ")
        )),
        Some(_) => Ok(()),
    }
}

/// Replays `witness` against `target`. With `probes`, also tries every probe input in each
/// state the run reaches: one the implementation refuses is fine (the model refuses it, or
/// the implementation is merely incomplete) as long as it changes nothing, and one it takes must be a step the model takes,
/// with that action and arguments. `seen` skips probes already checked from the same
/// observed state. With `strict`, a refused probe fails when the model enables it there.
pub fn replay<T: Target>(
    spec: &Path,
    model: &str,
    mut target: T,
    witness: &Witness,
    probes: &[Input],
    strict: bool,
    seen: &mut std::collections::HashSet<String>,
) -> Result<Verdict, String> {
    if strict {
        strict_allowed(spec, model)?;
    }
    let mut run = Run::new(&target.observe());
    let mut probe = |target: &T, run: &Run, probes: &[Input]| -> Result<Option<Verdict>, String> {
        for input in probes {
            let key = format!("{}|{}|{}", target.observe(), input.action, input.args);
            if !seen.insert(key) {
                continue;
            }
            let mut t = target.clone();
            if t.apply(input).is_err() {
                // A refusal must have no effect, as Jepsen asks of a failed operation.
                if t.observe() != target.observe() {
                    return Ok(Some(Verdict::Fail(format!(
                        "refused {} {} after step {} but changed its state",
                        input.action,
                        input.args,
                        run.lines.len() - 1
                    ))));
                }
                // Strict: the model must not enable what the implementation refused. A line
                // with the action and arguments and no state asks just that, as `spock trace`
                // reads a field left out as unknown.
                if strict {
                    let mut asked = run.clone();
                    asked.step(input, &serde_json::json!({}));
                    if check(spec, model, &asked)? == Verdict::Pass {
                        return Ok(Some(Verdict::Fail(format!(
                            "refused {} {} after step {}, which the model enables",
                            input.action,
                            input.args,
                            run.lines.len() - 1
                        ))));
                    }
                }
                continue;
            }
            let mut probed = run.clone();
            probed.step(input, &t.observe());
            if let Verdict::Fail(why) = check(spec, model, &probed)? {
                let at = run.lines.len() - 1;
                return Ok(Some(Verdict::Fail(format!(
                    "took {} {} after step {at}, which the model refuses: {why}",
                    input.action, input.args
                ))));
            }
        }
        Ok(None)
    };
    if let Some(fail) = probe(&target, &run, probes)? {
        return Ok(fail);
    }
    for input in &witness.inputs {
        if let Err(e) = target.apply(input) {
            return Ok(Verdict::Fail(format!(
                "refused {} {}: {e}",
                input.action, input.args
            )));
        }
        run.step(input, &target.observe());
        if let Some(fail) = probe(&target, &run, probes)? {
            return Ok(fail);
        }
    }
    if let Some(fail) = probe(&target, &run, witness.probe.as_slice())? {
        return Ok(fail);
    }
    check(spec, model, &run)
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
