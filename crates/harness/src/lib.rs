//! The closed loop: `spock check --cover actions` gives a shortest behavior for each action,
//! a driver replays only its inputs (action and arguments) against the implementation and
//! observes the implementation's real state after each step, and `spock trace` checks the
//! observed run against the model. Predicted states are never copied into the observation.

use std::cell::RefCell;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub mod audit;
pub mod eval;
pub mod pin;
pub mod quiet;
pub mod shrink;
pub mod views;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod refusals;
mod session;

pub use session::use_sessions;
use session::{Checker, Refused};

/// The `spock` binary: `$SPOCK_BIN`, or `spock` on the `PATH`.
pub fn spock() -> PathBuf {
    std::env::var_os("SPOCK_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| "spock".into())
}

/// The commit [`spock`] was built from, as its `--version` says (`b0a90b3`, `b0a90b3-dirty`),
/// or `unknown` for a build that doesn't say: what a result line records it came from.
pub fn spock_commit() -> String {
    std::process::Command::new(spock())
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            let open = text.find('(')?;
            let close = text[open..].find(')')? + open;
            Some(text[open + 1..close].to_owned())
        })
        .unwrap_or_else(|| "unknown".to_owned())
}

/// One step a test drives: an action's name and its arguments after `self`, as the
/// checker's JSON writes them.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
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
}

/// What the checker gave: a witness per reachable action, and the actions no behavior takes.
#[derive(Clone, Debug)]
pub struct Cover {
    /// The model's initial state, which only configures a driver (which acceptors, say);
    /// tests still observe the implementation's own initial state.
    pub init: Value,
    pub witnesses: Vec<Witness>,
    /// Actions without a witness, each with why: unreachable, unreachable within the
    /// model's constraints, or not reached within the budget.
    pub missed: Vec<String>,
    /// The model's hidden actions, or `None` from a `spock` too old to report them.
    pub hidden: Option<Vec<String>>,
}

/// Runs `spock check` with `args` and `--json` on `spec`. The report is cached under the
/// system's temporary directory by the binary, the arguments, and the text of every `.spock`
/// file in the spec's folder (a `use` reads its module from there, RFD0005), as seeded bugs
/// change the implementation and never the model.
fn check_json(spec: &Path, args: &[&str]) -> Result<Value, String> {
    let cache = check_cache(spec, args)?;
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

/// Where [`check_json`] caches the report of `spock check ARGS SPEC`.
fn check_cache(spec: &Path, args: &[&str]) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let binary = std::fs::metadata(spock()).and_then(|m| m.modified()).ok();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (spock(), binary, args).hash(&mut h);
    for (path, text) in spec_files(spec)? {
        (path, text).hash(&mut h);
    }
    Ok(std::env::temp_dir().join(format!("spock-check-{:016x}.json", h.finish())))
}

/// The spec and every other `.spock` file beside it, by file name, with their text: what
/// a check of `spec` may read.
fn spec_files(spec: &Path) -> Result<std::collections::BTreeMap<String, Vec<u8>>, String> {
    let mut files = std::collections::BTreeMap::new();
    let text = std::fs::read(spec).map_err(|e| format!("reading {}: {e}", spec.display()))?;
    files.insert(String::new(), text);
    let dir = spec.parent().unwrap_or(Path::new("."));
    for entry in std::fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|e| e == "spock") {
            let text =
                std::fs::read(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
            files.insert(
                path.file_name().unwrap().to_string_lossy().into_owned(),
                text,
            );
        }
    }
    Ok(files)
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
    // Every action the search did not reach, whatever the reason: a budget stop or a
    // constraint hides a goal as surely as an unreachable action does.
    let mut missed = Vec::new();
    for (key, why) in [
        ("unreachable", "unreachable"),
        (
            "unreachable_within_constraints",
            "unreachable within constraints",
        ),
        ("budget_exhausted", "not reached within the budget"),
    ] {
        missed.extend(
            coverage[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().map(|a| format!("{a} ({why})"))),
        );
    }
    let init = coverage["actions"][0]["trace"][0]["state"].clone();
    Ok(Cover {
        init,
        witnesses,
        missed,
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

/// The goals of one `--cover` family that have a case, each with its case. Every goal's
/// status is read: a status this harness doesn't know is an error, and a goal the budget cut
/// off is an error unless the caller set a budget, so no goal drops out silently.
fn reached(
    cases: &[(Value, Option<Value>)],
    family: &str,
    budget: bool,
) -> Result<Vec<(Value, Value)>, String> {
    let mut out = Vec::new();
    for (goal, case) in cases.iter().filter(|(g, _)| g["family"] == family) {
        match goal["status"].as_str() {
            Some("reached") => match case {
                Some(case) => out.push((goal.clone(), case.clone())),
                None => return Err(format!("a reached {family} goal has no case: {goal}")),
            },
            Some("unreachable" | "unreachable_within_constraints") => {}
            Some("budget_exhausted") if budget => {}
            Some("budget_exhausted") => {
                return Err(format!(
                    "a {family} goal was cut off by the search budget: {goal}"
                ));
            }
            other => return Err(format!("unknown {family} goal status {other:?}: {goal}")),
        }
    }
    Ok(out)
}

/// Runs `spock check --cover FAMILY --cases DIR` and reads the manifest `DIR/goals.json`:
/// every goal, with its case if it has one. DIR is under the system's temporary directory,
/// named by the binary, the spec's text and the arguments, as seeded bugs change the
/// implementation and never the model; a run there again finds the same cases.
fn cases(spec: &Path, args: &[&str]) -> Result<Vec<(Value, Option<Value>)>, String> {
    use std::hash::{Hash, Hasher};
    let text = std::fs::read(spec).map_err(|e| format!("reading {}: {e}", spec.display()))?;
    let binary = std::fs::metadata(spock()).and_then(|m| m.modified()).ok();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (spock(), binary, &text, args).hash(&mut h);
    let dir = std::env::temp_dir().join(format!("spock-cases-{:016x}", h.finish()));
    let manifest = dir.join("goals.json");
    if !manifest.exists() {
        let out = Command::new(spock())
            .arg("check")
            .args(args)
            .arg("--cases")
            .arg(&dir)
            .arg(spec)
            .output()
            .map_err(|e| format!("running {}: {e}", spock().display()))?;
        // 0, or 20 when a budget the caller set stopped the search: the manifest says which
        // goals that left out.
        if !matches!(out.status.code(), Some(0 | 20)) || !manifest.exists() {
            return Err(format!(
                "spock check --cases exited {:?}: {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    let read = |path: &Path| -> Result<Value, String> {
        let text = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        serde_json::from_slice(&text).map_err(|e| format!("reading {}: {e}", path.display()))
    };
    let manifest = read(&manifest)?;
    let goals = manifest["goals"]
        .as_array()
        .ok_or("goals.json has no goals")?;
    goals
        .iter()
        .map(|goal| {
            let case = match goal["case"].as_str() {
                Some(name) => Some(read(&dir.join(name))?),
                None => None,
            };
            Ok((goal.clone(), case))
        })
        .collect()
}

/// A case as a witness named `name`: the inputs it expects taken, then, when its last input
/// is one it expects refused, that input as the probe. A case with a hidden step, which no
/// driver can be told to take, is an error.
fn witness(name: String, case: &Value) -> Result<Witness, String> {
    if case["drivable"] == false {
        return Err(format!(
            "case {} goes through a hidden step: {case}",
            case["goal"]
        ));
    }
    let mut inputs: Vec<Input> = Vec::new();
    let mut probe = None;
    let all = case["inputs"].as_array().ok_or("a case without inputs")?;
    for (i, step) in all.iter().enumerate() {
        let input = Input {
            action: step["action"]
                .as_str()
                .ok_or("an input without an action")?
                .to_string(),
            args: step["args"].clone(),
        };
        match step["expect"].as_str() {
            Some("taken") => inputs.push(input),
            Some("refused") if i + 1 == all.len() => probe = Some(input),
            other => {
                return Err(format!(
                    "input {i} of case {} expects {other:?}",
                    case["goal"]
                ));
            }
        }
    }
    Ok(Witness {
        action: name,
        inputs,
        probe,
    })
}

/// Runs `spock check --cover guards --cases`: for each guard of an action `next` calls, a
/// behavior to a state where that guard alone is false, and the input it then disables.
/// Guards no call of `next` can make false alone are left out. Each witness is named
/// `ACTION#ID`, by its goal's id.
pub fn guards(spec: &Path, model: &str) -> Result<Vec<Witness>, String> {
    let all = cases(spec, &["--cover", "guards", "--model", model])?;
    reached(&all, "guard", false)?
        .into_iter()
        .map(|(goal, case)| {
            let name = format!(
                "{}#{}",
                goal["action"].as_str().unwrap_or_default(),
                goal["id"].as_str().unwrap_or_default()
            );
            witness(name, &case)
        })
        .collect()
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
    let all = cases(spec, &args)?;
    reached(&all, "write", max_distinct.is_some())?
        .into_iter()
        .map(|(goal, case)| {
            let name = format!(
                "{}!{}",
                goal["action"].as_str().unwrap_or_default(),
                goal["id"].as_str().unwrap_or_default()
            );
            witness(name, &case)
        })
        .collect()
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
        self.lines.push(Run::line(input, observed));
    }

    /// The line of a step that took `input` to `observed`.
    fn line<O: Serialize>(input: &Input, observed: &O) -> Value {
        serde_json::json!({ "action": input.action, "args": input.args, "state": observed })
    }

    /// The run's inputs: each line's action and arguments, after the initial state's.
    pub fn inputs(&self) -> Vec<Input> {
        self.lines[1..]
            .iter()
            .map(|l| Input {
                action: l["action"].as_str().unwrap_or_default().to_string(),
                args: l["args"].clone(),
            })
            .collect()
    }

    /// The run's lines so far, the initial state's first.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether the run has no line, not even the initial state's.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The number of steps logged after the initial observation.
    pub fn steps(&self) -> usize {
        self.lines.len() - 1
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
    /// The driver can't give the witness's `at`th input to the system, so the witness was
    /// not run to the end and nothing was judged.
    Unsupported {
        at: usize,
        input: Input,
        reason: String,
    },
    /// The implementation refused a step the model takes, or its observed run is not a
    /// behavior of the model.
    Fail(Failure),
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Pass => write!(f, "pass"),
            Verdict::Unsupported { at, input, reason } => write!(
                f,
                "skipped: the driver can't give {} {} (step {at}): {reason}",
                input.action, input.args
            ),
            Verdict::Fail(failure) => write!(f, "FAIL: {failure}"),
        }
    }
}

/// What kind of discrepancy a failure is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// No behavior of the model matches the observed run at the trigger step.
    Diverged,
    /// A behavior matches, and an invariant or step property fails on it.
    Violated(String),
    /// The implementation refused an input the model enables there.
    RefusedEnabled,
    /// The implementation refused an input and still changed its state.
    RefusalChangedState,
    /// The implementation took an input the model disables there.
    TookDisabled,
    /// The implementation took an input the model enables, with an effect the model's step
    /// doesn't have.
    WrongEffect,
    /// A view (another copy of some model fields the implementation keeps, [`views`])
    /// disagrees with the observation.
    ViewDisagrees,
    /// The implementation produced an output the model's types exclude
    /// ([`DriverError::Unmodelled`]).
    Unmodelled,
    /// The system certified it is idle where the model's fairness says it owes a step of its
    /// own in every state it could be in ([`quiet`], F0009).
    Quiescent,
}

/// A discrepancy, located at the input that showed it (the trigger), and its signature: what
/// a shorter input must show again to count as the same bug.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Failure {
    pub kind: Kind,
    /// How many of the run's inputs came before the trigger.
    pub at: usize,
    /// The input that showed the discrepancy: a step of the run, or a probe after `at` steps.
    pub trigger: Input,
    /// Whether the trigger was a probe, tried and not kept, rather than a step of the run.
    pub probe: bool,
    /// The kinds of `spock trace`'s misses at the trigger (`not_enabled`, `arguments`,
    /// `differs`).
    pub whys: std::collections::BTreeSet<String>,
    /// The state fields the misses say differ, by their top-level name.
    pub fields: std::collections::BTreeSet<String>,
    /// What differed, with values: `spock trace`'s differences at the trigger (`path`,
    /// `seen`, `spec`), or for a refusal that changed state, each changed field before and
    /// after. Recorded for the read; never part of the signature, since shrinking and
    /// renaming change values.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub differences: Vec<Value>,
    /// For people: what happened, with values.
    pub detail: String,
}

impl Failure {
    /// What a shrunk input must show again: everything but where, and the values. Whether
    /// the trigger was a probe or a step isn't part of it: a probe the implementation takes
    /// to a wrong state is the same bug as that step taken, and shrinking may turn one into
    /// the other.
    pub fn signature(&self) -> Signature {
        Signature {
            // A probe taken to a wrong state is a step that diverged, as the signature sees it.
            kind: match &self.kind {
                Kind::WrongEffect => Kind::Diverged,
                k => k.clone(),
            },
            action: self.trigger.action.clone(),
            whys: self
                .whys
                .iter()
                .map(|w| Signature::why(w).to_string())
                .collect(),
            fields: self.fields.clone(),
        }
    }
}

/// What makes two failures the same bug ([`Failure::signature`]): the kind (a wrong effect
/// counted as a divergence), the trigger's action, the kinds of `spock trace`'s misses
/// (`not_enabled` and `arguments` merged, [`Signature::why`]), and the top-level fields that
/// differ. Never values or positions.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signature {
    pub kind: Kind,
    pub action: String,
    pub whys: std::collections::BTreeSet<String>,
    pub fields: std::collections::BTreeSet<String>,
}

impl Signature {
    /// A miss kind as the signature sees it. `not_enabled` (no step of that action there) and
    /// `arguments` (a step of that action, with other arguments) both say the model doesn't
    /// take that input there, and a shrink that changes arguments can turn one into the
    /// other, so both are `not_taken` (RFD0018, Settled 6). The read keeps the raw kinds.
    pub fn why(kind: &str) -> &str {
        match kind {
            "not_enabled" | "arguments" => "not_taken",
            other => other,
        }
    }

    /// The fixed serialization: JSON with the fields in declaration order and the sets
    /// sorted, so the same signature is the same text, and its hash names the same folder.
    pub fn key(&self) -> String {
        serde_json::to_string(self).expect("a signature serializes")
    }
}

impl fmt::Display for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key())
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.detail)
    }
}

/// What a driver did with an input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// The system took the input, and its effects show in `observe` now.
    Took,
    /// The system refused the input and changed nothing. The reason is for people only: no
    /// verdict reads it.
    Refused(String),
    /// The driver can't give this input to the system. A witness step that is unsupported
    /// skips the witness; an unsupported probe is skipped. Both are counted, never judged.
    Unsupported(String),
}

/// What a rig saw when it gave the system no input ([`Target::wait`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The system took one step of its own, with that action and arguments; its effects show
    /// in `observe` now.
    Stepped(Input),
    /// No step of the system's is enabled at any future time without an input: no runnable
    /// task, no armed timer at any deadline, no pending callback.
    Idle,
    /// Nothing came within the rig's budget, and the rig can't say more.
    Elapsed,
    /// The rig can't wait for this system.
    Unsupported,
}

/// Why a driver stopped a run. Neither is a refusal by the system, which is
/// `Ok(Applied::Refused)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverError {
    /// The driver itself failed: a bug in the test or its setup, never a verdict on the
    /// system. It aborts the run with [`RunError::Driver`].
    Broken(String),
    /// The system produced an output the model's types exclude (a message kind the model has
    /// no case for, an id outside its set), so the driver can't observe it as model values.
    /// The replay fails at the input that produced it ([`Kind::Unmodelled`]), as a state
    /// outside its types fails `TypeOK`. Only for outputs the model rules out: one it merely
    /// leaves out is `Broken` until the model covers it.
    Unmodelled(String),
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriverError::Broken(why) => write!(f, "driver error: {why}"),
            DriverError::Unmodelled(what) => {
                write!(f, "the system produced what the model's types exclude: {what}")
            }
        }
    }
}

impl std::error::Error for DriverError {}

impl From<String> for DriverError {
    fn from(why: String) -> Self {
        DriverError::Broken(why)
    }
}

impl From<&str> for DriverError {
    fn from(why: &str) -> Self {
        DriverError::Broken(why.to_string())
    }
}

/// A closure that turns a generated module's `DriverError` (`spock types --lang rust`) into
/// the harness's, case for case: `.map_err(harness::from_generated!(ring::generated::DriverError))`.
/// Each model's generated module declares its own type, so the conversion is written where
/// that type is named.
#[macro_export]
macro_rules! from_generated {
    ($generated:path) => {
        |e: $generated| {
            type Generated = $generated;
            match e {
                Generated::Broken(why) => $crate::DriverError::Broken(why),
                Generated::Unmodelled(what) => $crate::DriverError::Unmodelled(what),
            }
        }
    };
}

impl From<DriverError> for String {
    fn from(e: DriverError) -> String {
        e.to_string()
    }
}

/// Why a run ended with no verdict.
#[derive(Debug)]
pub enum RunError {
    /// The driver failed.
    Driver(DriverError),
    /// `spock` failed, or said something the harness can't read.
    Spock(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Driver(e) => write!(f, "{e}"),
            RunError::Spock(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<DriverError> for RunError {
    fn from(e: DriverError) -> Self {
        RunError::Driver(e)
    }
}

impl From<String> for RunError {
    fn from(why: String) -> Self {
        RunError::Spock(why)
    }
}

impl From<RunError> for String {
    fn from(e: RunError) -> String {
        e.to_string()
    }
}

static UNSUPPORTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many inputs (witness steps and probes) drivers in this process said were unsupported.
pub fn unsupported() -> usize {
    UNSUPPORTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// What `spock trace` said of a run.
#[derive(Clone, Debug)]
pub enum Traced {
    /// A behavior matches, and nothing fails on it.
    Matches {
        /// The most states the run could have been in at one of its lines.
        most: u64,
    },
    /// No behavior matches the run's `line`th line (from 1, the initial state's).
    Diverges {
        line: usize,
        whys: std::collections::BTreeSet<String>,
        fields: std::collections::BTreeSet<String>,
        /// Each miss's differences, with values (`path`, `seen`, `spec`).
        differences: Vec<Value>,
        report: String,
    },
    /// A behavior matches up to `line`, and `name` fails there.
    Violated {
        name: String,
        line: usize,
        report: String,
    },
}

impl Traced {
    /// The line (from 1, the initial state's) a divergence or violation is at.
    pub fn line(&self) -> Option<usize> {
        match self {
            Traced::Matches { .. } => None,
            Traced::Diverges { line, .. } | Traced::Violated { line, .. } => Some(*line),
        }
    }
}

/// How a test drives an implementation: apply one input, and observe its state as the
/// trace's JSON. A refusal is `Ok(Applied::Refused)`; an `Err` is the driver's own failure
/// and aborts the run.
pub trait Target: Clone {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError>;
    fn observe(&self) -> Result<Value, DriverError>;
    /// Whether the rig waits for the system's own steps (F0010, F0011): the logged actions
    /// the model's `inputs` leaves out, which the harness reads from the model. A run never
    /// gives one: where a witness has one, it waits for the system's own step instead. A rig
    /// that forces every step (to compare with one that waits) says no, and is given them as
    /// inputs. Yes by default; a model without `inputs` has no own steps.
    fn waits(&self) -> bool {
        true
    }
    /// Gives no input and lets the system take one step of its own, if it has one to take
    /// ([`Waited`]). Only for a rig that [`Target::waits`] on a model with own steps.
    ///
    /// Lifecycle: a rig holds the system's own steps between inputs (it pauses its
    /// scheduler and doesn't advance its clock) and releases exactly one per call, so each
    /// line of a run is one step. `Idle` is a certificate: no step of the system's is enabled
    /// at any future time with no input, so the harness may fail the run on it; `Elapsed`
    /// says only that nothing came within the rig's budget, and never fails a run. The
    /// harness waits on clones, so a clone carries the held steps, timers and clock.
    fn wait(&mut self) -> Result<Waited, DriverError> {
        Ok(Waited::Unsupported)
    }
    /// Other copies of model fields the implementation keeps (persisted state, what the
    /// application was handed), each of which must agree with `observe` in every state the
    /// harness checks ([`views`]). None by default.
    fn views(&self) -> Result<Vec<views::View>, DriverError> {
        Ok(vec![])
    }
    /// Which of the model's fields `observe` reports: every one by default, which `spock
    /// trace` then requires. A rig that can't see some (a network's queue, a server's inbox)
    /// says [`Fields::Logged`], and the run could be in every state that agrees with what it
    /// does report (F0009).
    fn fields(&self) -> Fields {
        Fields::Every
    }
}

/// Which of the model's fields a rig reports ([`Target::fields`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fields {
    /// Every one: `spock trace --require-all-fields`.
    #[default]
    Every,
    /// Only those it logs.
    Logged,
}

impl Fields {
    /// The flags `spock trace` takes for it.
    pub(crate) fn flags(self) -> &'static [&'static str] {
        match self {
            Fields::Every => &["--require-all-fields"],
            Fields::Logged => &[],
        }
    }
}

/// The failure when `target`'s views disagree with `observed` after `at` steps, `trigger`
/// being the step or probe that led there.
fn view_failure<T: Target>(
    target: &T,
    observed: &Value,
    at: usize,
    trigger: &Input,
    probe: bool,
) -> Result<Option<Failure>, DriverError> {
    let differences = views::disagreements(observed, &target.views()?);
    if differences.is_empty() {
        return Ok(None);
    }
    let fields = differences
        .iter()
        .filter_map(|d| d["path"].as_str())
        .map(|p| p.split(['.', '[']).next().unwrap_or(p).to_string())
        .collect();
    let first = &differences[0];
    let detail = format!(
        "after {} {} (step {at}), view {} has {} = {} where the observation has {}",
        trigger.action,
        trigger.args,
        first["view"],
        first["path"],
        first["in_view"],
        first["observed"]
    );
    Ok(Some(Failure {
        kind: Kind::ViewDisagrees,
        at,
        trigger: trigger.clone(),
        probe,
        whys: Default::default(),
        fields,
        differences,
        detail,
    }))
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
/// the implementation is merely incomplete) as long as it changes nothing, and one it takes
/// must be a step the model takes, with that action and arguments. `seen` skips probes
/// already checked from the same observed state. With `strict`, a refused probe fails when
/// the model enables it there. A driver error aborts the replay with `RunError::Driver`.
pub fn replay<T: Target>(
    spec: &Path,
    model: &str,
    target: T,
    witness: &Witness,
    probes: &[Input],
    strict: bool,
    seen: &mut std::collections::HashSet<String>,
) -> Result<Verdict, RunError> {
    replay_probing(spec, model, target, witness, probes, strict, seen, &|_| {
        true
    })
}

/// The line `spock trace` named in a failure.
/// [`replay`], trying `probes` only in the states after `probe_at(k)` steps for which it's
/// true (the witness's own probe is always tried at the end).
#[allow(clippy::too_many_arguments)]
pub fn replay_probing<T: Target>(
    spec: &Path,
    model: &str,
    target: T,
    witness: &Witness,
    probes: &[Input],
    strict: bool,
    seen: &mut std::collections::HashSet<String>,
    probe_at: &dyn Fn(usize) -> bool,
) -> Result<Verdict, RunError> {
    let blame = RefCell::new(None);
    let run = probing_run(
        spec, model, target, witness, probes, strict, seen, probe_at, &blame,
    );
    match (run, blame.into_inner()) {
        (Err(RunError::Driver(DriverError::Unmodelled(what))), Some(Blame { at, input, probe })) => {
            let detail = format!(
                "{} {} after step {at} produced what the model's types exclude: {what}",
                input.action, input.args
            );
            Ok(Verdict::Fail(Failure {
                kind: Kind::Unmodelled,
                at,
                trigger: input,
                probe,
                whys: Default::default(),
                fields: Default::default(),
                differences: vec![],
                detail,
            }))
        }
        (run, _) => run,
    }
}

/// The input a run gave last, which an unmodelled output that follows is blamed on.
struct Blame {
    /// How many of the run's inputs came before it.
    at: usize,
    input: Input,
    probe: bool,
}

/// [`replay_probing`], recording in `blame` each input as it is given, so that an
/// [`DriverError::Unmodelled`] can be placed. An unmodelled initial state (no input yet)
/// stays an error: there is no input to fail.
#[allow(clippy::too_many_arguments)]
fn probing_run<T: Target>(
    spec: &Path,
    model: &str,
    mut target: T,
    witness: &Witness,
    probes: &[Input],
    strict: bool,
    seen: &mut std::collections::HashSet<String>,
    probe_at: &dyn Fn(usize) -> bool,
    blame: &RefCell<Option<Blame>>,
) -> Result<Verdict, RunError> {
    if strict {
        strict_allowed(spec, model)?;
    }
    let mut run = Run::new(&target.observe()?);
    let mut checker = Checker::new(spec, model, target.fields())?;
    // The steps the run waits for rather than gives (F0011): none for a rig that forces them.
    let own = if target.waits() {
        checker.own()?
    } else {
        Vec::new()
    };
    let fail = |kind, at, trigger: &Input, probe, whys, fields, differences, detail| {
        Ok(Some(Verdict::Fail(Failure {
            kind,
            at,
            trigger: trigger.clone(),
            probe,
            whys,
            fields,
            differences,
            detail,
        })))
    };
    let mut probe = |target: &mut T,
                     run: &Run,
                     probes: &[Input]|
     -> Result<Option<Verdict>, RunError> {
        let at = run.lines.len() - 1;
        let before = target.observe()?;
        // Wait for the system's own steps on a copy at every state the run visits (F0009):
        // states the model can't tell apart may differ in what the system has armed, so a
        // wait is never skipped as seen.
        match quiet::settle(target, &own, run, &mut checker, quiet::After::Run)? {
            quiet::Settled::Failed(verdict) => return Ok(Some(verdict)),
            quiet::Settled::Idle(idle) => *target = idle,
            quiet::Settled::Other => {}
        }
        // A probe is tried on a copy and not kept: once tried, later outputs are the run's.
        let outer = blame.replace(None);
        for input in probes {
            let key = format!("{}|{}|{}", before, input.action, input.args);
            if seen.contains(&key) {
                continue;
            }
            let mut t = target.clone();
            blame.replace(Some(Blame {
                at,
                input: input.clone(),
                probe: true,
            }));
            match t.apply(input)? {
                Applied::Took => {}
                Applied::Unsupported(_) => {
                    UNSUPPORTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    seen.insert(key);
                    continue;
                }
                Applied::Refused(_) => {
                    // A refusal must have no effect, as Jepsen asks of a failed operation.
                    let after = t.observe()?;
                    if after != before {
                        let fields = changed_fields(&before, &after);
                        let differences = fields
                                .iter()
                                .map(|f| {
                                    serde_json::json!({"path": f, "before": before.get(f), "after": after.get(f)})
                                })
                                .collect();
                        let detail = format!(
                            "refused {} {} after step {at} but changed its state",
                            input.action, input.args
                        );
                        return fail(
                            Kind::RefusalChangedState,
                            at,
                            input,
                            true,
                            Default::default(),
                            fields,
                            differences,
                            detail,
                        );
                    }
                    // The refusal left the model where it was, so the system owes what it did.
                    if let quiet::Settled::Failed(verdict) =
                        quiet::settle(&t, &own, run, &mut checker, quiet::After::Refused(input))?
                    {
                        return Ok(Some(verdict));
                    }
                    // Strict: the model must not enable what the implementation refused.
                    if strict {
                        match checker.refused(run, input)? {
                            // The run before the probe already fails: that is the failure,
                            // not the probe's.
                            Refused::Before(traced) => {
                                return Ok(Some(judge(&run.inputs(), traced)));
                            }
                            Refused::Disabled => {}
                            Refused::Enabled => {
                                let detail = format!(
                                    "refused {} {} after step {at}, which the model enables",
                                    input.action, input.args
                                );
                                return fail(
                                    Kind::RefusedEnabled,
                                    at,
                                    input,
                                    true,
                                    Default::default(),
                                    Default::default(),
                                    vec![],
                                    detail,
                                );
                            }
                        }
                    }
                    seen.insert(key);
                    continue;
                }
            }
            let last = run.len() + 1;
            let observed = t.observe()?;
            if let Some(f) = view_failure(&t, &observed, at, input, true)? {
                return Ok(Some(Verdict::Fail(f)));
            }
            let traced = checker.taken(run, input, &observed)?;
            // The run before the probe already fails: that is the failure, not the probe's.
            if traced.line().is_some_and(|line| line < last) {
                return Ok(Some(judge(&run.inputs(), traced)));
            }
            match traced {
                Traced::Matches { .. } => {
                    // A probe's state is a state of the run: wait there too.
                    let after = quiet::After::Took(input, &observed);
                    if let quiet::Settled::Failed(verdict) =
                        quiet::settle(&t, &own, run, &mut checker, after)?
                    {
                        return Ok(Some(verdict));
                    }
                }
                Traced::Diverges {
                    whys,
                    fields,
                    differences,
                    report,
                    ..
                } => {
                    let kind = if whys.contains("differs") {
                        Kind::WrongEffect
                    } else {
                        Kind::TookDisabled
                    };
                    let detail = format!(
                        "took {} {} after step {at}, which the model {}: {report}",
                        input.action,
                        input.args,
                        if kind == Kind::WrongEffect {
                            "takes differently"
                        } else {
                            "refuses"
                        }
                    );
                    return fail(kind, at, input, true, whys, fields, differences, detail);
                }
                Traced::Violated { name, report, .. } => {
                    let detail = format!(
                        "took {} {} after step {at}: {report}",
                        input.action, input.args
                    );
                    return fail(
                        Kind::Violated(name),
                        at,
                        input,
                        true,
                        Default::default(),
                        Default::default(),
                        vec![],
                        detail,
                    );
                }
            }
            seen.insert(key);
        }
        blame.replace(outer);
        Ok(None)
    };
    let some = |k: usize| if probe_at(k) { probes } else { &[][..] };
    // Whether the system took another own step than the witness's, or none (F0009).
    let mut lost = false;
    if let Some(fail) = probe(&mut target, &run, some(0))? {
        return Ok(fail);
    }
    for (i, input) in witness.inputs.iter().enumerate() {
        blame.replace(Some(Blame {
            at: i,
            input: input.clone(),
            probe: false,
        }));
        // A step the system takes by itself isn't given: the run waits for it (F0009). If the
        // system takes another, or none, the witness's aim is lost: the run goes on with the
        // witness's inputs alone, and an input refused after that isn't judged, since the
        // model may not enable it on the path the system took. The waits at each state judge
        // whether the system may stop there.
        if own.contains(&input.action) {
            if lost {
                continue;
            }
            let Waited::Stepped(taken) = target.wait()? else {
                lost = true;
                continue;
            };
            let observed = target.observe()?;
            if let Some(f) = view_failure(&target, &observed, i, &taken, false)? {
                return Ok(Verdict::Fail(f));
            }
            run.step(&taken, &observed);
            if let Some(fail) = probe(&mut target, &run, some(i + 1))? {
                return Ok(fail);
            }
            lost |= taken != *input;
            continue;
        }
        match target.apply(input)? {
            Applied::Took => {}
            Applied::Refused(_) if lost => continue,
            Applied::Refused(why) => {
                let detail = format!("refused {} {}: {why}", input.action, input.args);
                return fail(
                    Kind::RefusedEnabled,
                    i,
                    input,
                    false,
                    Default::default(),
                    Default::default(),
                    vec![],
                    detail,
                )
                .map(Option::unwrap);
            }
            Applied::Unsupported(reason) => {
                UNSUPPORTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Ok(Verdict::Unsupported {
                    at: i,
                    input: input.clone(),
                    reason,
                });
            }
        }
        let observed = target.observe()?;
        if let Some(f) = view_failure(&target, &observed, i, input, false)? {
            return Ok(Verdict::Fail(f));
        }
        run.step(input, &observed);
        if let Some(fail) = probe(&mut target, &run, some(i + 1))? {
            return Ok(fail);
        }
    }
    if let Some(fail) = probe(&mut target, &run, witness.probe.as_slice())? {
        return Ok(fail);
    }
    // The run's own inputs, which a lost aim may have cut short or changed.
    Ok(judge(&run.inputs(), checker.whole(&run)?))
}

/// The verdict on a run of `inputs` that `spock trace` judged `traced`: a failure's trigger is
/// the input of the line it names.
pub fn judge(inputs: &[Input], traced: Traced) -> Verdict {
    let (kind, line, whys, fields, differences, report) = match traced {
        Traced::Matches { .. } => return Verdict::Pass,
        Traced::Diverges {
            line,
            whys,
            fields,
            differences,
            report,
        } => (Kind::Diverged, line, whys, fields, differences, report),
        Traced::Violated { name, line, report } => (
            Kind::Violated(name),
            line,
            Default::default(),
            Default::default(),
            vec![],
            report,
        ),
    };
    // Line 1 is the initial state, line k + 1 the state after the kth input.
    let at = line.saturating_sub(2).min(inputs.len().saturating_sub(1));
    let trigger = inputs.get(at).cloned().unwrap_or(Input {
        action: "init".into(),
        args: Value::Null,
    });
    Verdict::Fail(Failure {
        kind,
        at,
        trigger,
        probe: false,
        whys,
        fields,
        differences,
        detail: report,
    })
}

/// The top-level fields whose values differ between two observations.
fn changed_fields(a: &Value, b: &Value) -> std::collections::BTreeSet<String> {
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
        return ["(state)".to_string()].into();
    };
    a.keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect()
}

/// A path's top-level field: `node[s1].ballot` and `node.s1` are both `node`.
fn top_field(path: &str) -> String {
    path.split(['.', '[']).next().unwrap_or(path).to_string()
}

static TRACE_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many times this process has run `spock trace`.
pub fn trace_calls() -> usize {
    TRACE_CALLS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Runs `spock trace --require-all-fields` on `run`.
pub fn check(spec: &Path, model: &str, run: &Run) -> Result<Verdict, String> {
    let inputs: Vec<Input> = run.inputs();
    Ok(judge(&inputs, trace(spec, model, run)?))
}

/// Runs `spock trace --require-all-fields --json` on `run` and reads its outcome. A coverage
/// gate that fails, or an error, is an `Err`: neither says the implementation is wrong.
pub fn trace(spec: &Path, model: &str, run: &Run) -> Result<Traced, String> {
    trace_fields(spec, model, run, Fields::Every)
}

/// [`trace`] of a run that reports `fields`.
pub(crate) fn trace_fields(
    spec: &Path,
    model: &str,
    run: &Run,
    fields: Fields,
) -> Result<Traced, String> {
    TRACE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut child = Command::new(spock())
        .arg("trace")
        .args(fields.flags())
        .args(["--json", "--model", model])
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
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock trace exited {:?} with no JSON ({e}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    traced(&report).map_err(|e| format!("spock trace exited {:?}: {e}", out.status.code()))
}

/// What a report of `spock trace --json` (or of `--session`) says of a run. A coverage gate
/// that fails, or an error, is an `Err`: neither says the implementation is wrong.
fn traced(report: &Value) -> Result<Traced, String> {
    let outcome = &report["outcome"];
    let line = outcome["line"].as_u64().unwrap_or(0) as usize;
    let text = || {
        let mut s = report["outcome"].to_string();
        s.truncate(600);
        s
    };
    match outcome["kind"].as_str() {
        Some("matches") => Ok(Traced::Matches {
            most: report["most"].as_u64().unwrap_or(0),
        }),
        Some("diverges") => {
            let misses = outcome["misses"].as_array().cloned().unwrap_or_default();
            let whys = misses
                .iter()
                .filter_map(|m| m["why"]["kind"].as_str().map(str::to_string))
                .collect();
            let differences: Vec<Value> = misses
                .iter()
                .flat_map(|m| {
                    m["why"]["differences"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                })
                .collect();
            let fields = differences
                .iter()
                .filter_map(|d| d["path"].as_str().map(top_field))
                .collect();
            Ok(Traced::Diverges {
                line,
                whys,
                fields,
                differences,
                report: text(),
            })
        }
        Some("invariant" | "step_property") => Ok(Traced::Violated {
            name: outcome["name"].as_str().unwrap_or_default().to_string(),
            line,
            report: text(),
        }),
        _ => Err(text()),
    }
}

#[cfg(test)]
mod check_cache_tests {
    use super::check_cache;

    #[test]
    fn editing_a_module_the_spec_uses_misses_the_cache() {
        let dir = std::env::temp_dir().join(format!("check-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (top, used) = (dir.join("top.spock"), dir.join("used.spock"));
        std::fs::write(&top, "use used { }\n").unwrap();
        std::fs::write(&used, "// v1\n").unwrap();
        let before = check_cache(&top, &["--cover", "actions"]).unwrap();
        assert_eq!(before, check_cache(&top, &["--cover", "actions"]).unwrap());
        std::fs::write(&used, "// v2\n").unwrap();
        let after = check_cache(&top, &["--cover", "actions"]).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(before, after);
    }
}

#[cfg(test)]
mod goal_status_tests {
    use super::{reached, witness};
    use serde_json::{Value, json};

    fn manifest(statuses: &[&str]) -> Vec<(Value, Option<Value>)> {
        let case = json!({"goal": "g", "inputs": []});
        statuses
            .iter()
            .map(|s| (json!({"family": "guard", "status": s}), Some(case.clone())))
            .collect()
    }

    #[test]
    fn only_reached_goals_have_witnesses() {
        let r = manifest(&[
            "reached",
            "unreachable",
            "unreachable_within_constraints",
            "reached",
        ]);
        assert_eq!(reached(&r, "guard", false).unwrap().len(), 2);
        assert!(
            reached(&r, "write", false).unwrap().is_empty(),
            "another family's goals"
        );
    }

    #[test]
    fn a_goal_the_budget_cut_off_is_an_error_without_a_budget() {
        let r = manifest(&["reached", "budget_exhausted"]);
        assert!(reached(&r, "guard", false).is_err());
        assert_eq!(reached(&r, "guard", true).unwrap().len(), 1);
    }

    #[test]
    fn an_unknown_status_or_a_reached_goal_without_a_case_is_an_error() {
        assert!(reached(&manifest(&["maybe"]), "guard", false).is_err());
        let no_case = vec![(json!({"family": "guard", "status": "reached"}), None)];
        assert!(reached(&no_case, "guard", false).is_err());
    }

    #[test]
    fn a_case_ending_in_a_refusal_is_a_witness_with_a_probe() {
        let case = json!({"goal": "g", "drivable": true, "inputs": [
            {"action": "S::a", "args": [1], "expect": "taken"},
            {"action": "S::b", "args": [], "expect": "refused"},
        ]});
        let w = witness("S::b#g".into(), &case).unwrap();
        assert_eq!(w.inputs.len(), 1);
        assert_eq!(w.probe.expect("a probe").action, "S::b");
        let hidden = json!({"goal": "g", "drivable": false, "inputs": []});
        assert!(witness("x".into(), &hidden).is_err());
        let refused_early = json!({"goal": "g", "inputs": [
            {"action": "S::a", "args": [], "expect": "refused"},
            {"action": "S::b", "args": [], "expect": "taken"},
        ]});
        assert!(witness("x".into(), &refused_early).is_err());
    }
}

#[cfg(test)]
mod signature_tests {
    use super::{Failure, Input, Kind};
    use serde_json::json;

    fn failure(whys: &[&str]) -> Failure {
        Failure {
            kind: Kind::TookDisabled,
            at: 3,
            trigger: Input {
                action: "S::put".into(),
                args: json!([0]),
            },
            probe: true,
            whys: whys.iter().map(|w| w.to_string()).collect(),
            fields: Default::default(),
            differences: vec![],
            detail: String::new(),
        }
    }

    #[test]
    fn not_enabled_and_arguments_are_one_signature() {
        let a = failure(&["not_enabled"]).signature();
        assert_eq!(a, failure(&["arguments"]).signature());
        assert_eq!(a, failure(&["arguments", "not_enabled"]).signature());
        assert!(a.key().contains("not_taken"), "{}", a.key());
        assert_ne!(a, failure(&["differs"]).signature());
    }
}
