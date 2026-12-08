//! Waiting for a system's own steps, and the quiescence verdict (F0009).
//!
//! A rig whose model says which inputs it gives (`driven`) leaves the system's other actions
//! to the system. At each state a run reaches, the harness waits on a copy of the system:
//! each own step it takes is a line `spock trace` checks, as any step is, until the system
//! says it is idle, nothing comes, or it has taken [`MOST`] steps. If it is idle where the
//! model's fairness says it owes a step of its own in every state it could be in, no fair
//! behavior of the model stays put there: the run fails with [`Kind::Quiescent`]. Where the
//! states disagree, or the rig can only say nothing came in time, the wait is inconclusive
//! and counted, never a failure.
//!
//! A copy that took own steps is thrown away, so the run goes on as before. A copy that was
//! idle without a step is kept: the model can't tell it from the system before the wait, and a
//! real system sits there between a client's inputs. Throwing it away would hide bugs in going
//! idle itself, such as a worker that parks and then misses a wakeup. A refused probe is waited
//! on too: the model's state is the same, so is what the system owes, but a refusal may have
//! changed what the model can't see.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::session::{Checker, Holds, Idle};
use serde_json::Value;

use crate::views::View;
use crate::{
    Applied, DriverError, Failure, Fields, Input, Kind, Run, RunError, Target, Traced, Verdict,
    Waited, judge,
};

/// The most own steps one wait takes before calling the system busy.
pub const MOST: usize = 64;

/// How the waits in this process ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Waits that ran.
    pub waits: usize,
    /// Idle where the model owes nothing: fine.
    pub settled: usize,
    /// Idle where the model owes a step in every state: a failure.
    pub quiescent: usize,
    /// Idle where some states owe a step and some don't, or nothing came in time where the
    /// model owes one: can't tell.
    pub inconclusive: usize,
    /// Still stepping after [`MOST`] steps.
    pub busy: usize,
    /// The rig can't wait.
    pub unsupported: usize,
    /// Waits that ended `Idle` (settled, quiescent or inconclusive).
    pub idle: usize,
    /// Idle waits where the run could be in more than one state: how often the frontier, not
    /// the observation, decides.
    pub several: usize,
    /// Quiescent failures where the run could be in more than one state.
    pub quiescent_several: usize,
}

/// How a wait ended, as an index into [`WAITS`], in [`Counts`]' order.
#[derive(Clone, Copy)]
enum Ended {
    Waited,
    Settled,
    Quiescent,
    Inconclusive,
    Busy,
    Unsupported,
    Idle,
    Several,
    QuiescentSeveral,
}

impl Ended {
    /// How many ways a wait can end: [`WAITS`]' size.
    const ALL: usize = Ended::QuiescentSeveral as usize + 1;
}

static WAITS: [AtomicUsize; Ended::ALL] = [const { AtomicUsize::new(0) }; Ended::ALL];

/// How the waits in this process have ended so far. Process-wide: tests that run in parallel
/// add to the same counts.
pub fn counts() -> Counts {
    let n = |e: Ended| WAITS[e as usize].load(Ordering::Relaxed);
    Counts {
        waits: n(Ended::Waited),
        settled: n(Ended::Settled),
        quiescent: n(Ended::Quiescent),
        inconclusive: n(Ended::Inconclusive),
        busy: n(Ended::Busy),
        unsupported: n(Ended::Unsupported),
        idle: n(Ended::Idle),
        several: n(Ended::Several),
        quiescent_several: n(Ended::QuiescentSeveral),
    }
}

fn count(e: Ended) {
    WAITS[e as usize].fetch_add(1, Ordering::Relaxed);
}

/// Whether `target`'s system takes `action` by itself.
pub fn own<T: Target>(target: &T, action: &str) -> bool {
    target.own().contains(&action)
}

/// How a wait ended.
pub(crate) enum Settled<T> {
    /// The system took an own step no behavior of the model takes, or is idle where the model
    /// owes one.
    Failed(Verdict),
    /// The system was idle without a step, and is now this copy, which the run keeps.
    Idle(T),
    /// Anything else, including a rig with no own actions: the run goes on as before.
    Other,
}

/// What `target` was given since the end of the run it waits after.
#[derive(Clone, Copy)]
pub(crate) enum After<'a> {
    /// Nothing: it is where the run is.
    Run,
    /// A probe it refused, which leaves the model where it was.
    Refused(&'a Input),
    /// A probe it took, and what it showed after.
    Took(&'a Input, &'a serde_json::Value),
}

/// Waits on a copy of `target` after `run` and `after` (F0009).
pub(crate) fn settle<T: Target>(
    target: &T,
    run: &Run,
    checker: &mut Checker,
    after: After,
) -> Result<Settled<T>, RunError> {
    if target.own().is_empty() {
        return Ok(Settled::Other);
    }
    if let Some(failed) = checker.branch(run)? {
        return Ok(Settled::Failed(judge(&run.inputs(), failed)));
    }
    let (last, at) = match after {
        After::Run => (run.inputs().pop(), run.steps()),
        After::Refused(input) => (Some(input.clone()), run.steps()),
        After::Took(input, observed) => {
            if let Some(failed) = checker.branch_line(&Run::line(input, observed))? {
                checker.rewind()?;
                return Ok(Settled::Failed(judge(&run.inputs(), failed)));
            }
            (Some(input.clone()), run.steps() + 1)
        }
    };
    count(Ended::Waited);
    let mut t = Waiting { target: target.clone(), idle_without_step: false };
    let waited = wait(&mut t, checker, at, last);
    // Rewind whatever the wait ended in, an error too, so the session stays the run's.
    checker.rewind()?;
    Ok(match waited? {
        Some(verdict) => Settled::Failed(verdict),
        None if t.idle_without_step => Settled::Idle(t.target),
        None => Settled::Other,
    })
}

/// A copy of a system waited on, and whether it was idle without taking a step.
struct Waiting<T> {
    target: T,
    idle_without_step: bool,
}

/// Waits on `t`, the session marked where the run is (`at` steps, `last` the test's last
/// input): a failing verdict, or `None`.
fn wait<T: Target>(
    t: &mut Waiting<T>,
    checker: &mut Checker,
    at: usize,
    last: Option<Input>,
) -> Result<Option<Verdict>, RunError> {
    let mut taken: Vec<Input> = vec![];
    loop {
        match t.target.wait()? {
            Waited::Stepped(input) => {
                let observed = t.target.observe()?;
                if let Some(failed) = checker.branch_line(&Run::line(&input, &observed))? {
                    return Ok(Some(Verdict::Fail(own_failure(failed, at, input))));
                }
                taken.push(input);
                if taken.len() == MOST {
                    count(Ended::Busy);
                    return Ok(None);
                }
            }
            Waited::Idle => {
                // What the idle system shows: a line of no step in particular, which narrows
                // the states it could be in to those that agree with it.
                let observed = t.target.observe()?;
                let line = serde_json::json!({"action": null, "args": [], "state": observed});
                if let Some(failed) = checker.branch_line(&line)? {
                    let idle = Input { action: "idle".into(), args: serde_json::json!([]) };
                    return Ok(Some(Verdict::Fail(own_failure(failed, at, idle))));
                }
                let owes = checker.owes(Idle::Seen)?;
                count(Ended::Idle);
                let several = owes.candidates > 1;
                if several {
                    count(Ended::Several);
                }
                match owes.holds {
                    Holds::All => {
                        count(Ended::Quiescent);
                        if several {
                            count(Ended::QuiescentSeveral);
                        }
                        let failure = quiescent(at, last, &taken, owes.obligations);
                        return Ok(Some(Verdict::Fail(failure)));
                    }
                    Holds::Some => count(Ended::Inconclusive),
                    Holds::None => count(Ended::Settled),
                }
                t.idle_without_step = taken.is_empty();
                return Ok(None);
            }
            Waited::Elapsed => {
                // Weak fairness bounds no time: silence past a budget is never a failure.
                match checker.owes(Idle::Unseen)?.holds {
                    Holds::None => count(Ended::Settled),
                    Holds::All | Holds::Some => count(Ended::Inconclusive),
                }
                return Ok(None);
            }
            Waited::Unsupported => {
                count(Ended::Unsupported);
                return Ok(None);
            }
        }
    }
}

/// The failure of an own step, `input`, that no behavior of the model takes after `at` steps
/// of the run and the own steps since.
fn own_failure(traced: Traced, at: usize, input: Input) -> Failure {
    let (kind, whys, fields, differences, report) = match traced {
        Traced::Diverges { whys, fields, differences, report, .. } => {
            (Kind::Diverged, whys, fields, differences, report)
        }
        Traced::Violated { name, report, .. } => {
            (Kind::Violated(name), Default::default(), Default::default(), vec![], report)
        }
        Traced::Matches { .. } => unreachable!("a branch line fails"),
    };
    let detail = format!(
        "the system took {} {} by itself after step {at}: {report}",
        input.action, input.args
    );
    Failure { kind, at, trigger: input, probe: true, whys, fields, differences, detail }
}

/// The failure of a system idle after `at` steps of the run, `last` the test's last input
/// before it (the run's, or the probe waited after), `taken` the own steps since, where every
/// state owes one of `obligations`. The signature carries the obligations, so two idle bugs
/// after the same input are told apart.
fn quiescent(at: usize, last: Option<Input>, taken: &[Input], obligations: Vec<String>) -> Failure {
    let trigger =
        last.unwrap_or_else(|| Input { action: "init".into(), args: serde_json::json!([]) });
    let since = if taken.is_empty() {
        String::new()
    } else {
        let steps: Vec<String> = taken.iter().map(|i| format!("{} {}", i.action, i.args)).collect();
        format!(" and its own steps {}", steps.join(", "))
    };
    let detail = format!(
        "after {} {} (step {at}){since} the system is idle, but in every state it could be in \
         the model's fairness says it owes a step of {}",
        trigger.action,
        trigger.args,
        obligations.join(", ")
    );
    Failure {
        kind: Kind::Quiescent,
        at,
        trigger,
        probe: true,
        whys: BTreeSet::from(["quiescent".to_string()]),
        fields: obligations.into_iter().collect(),
        differences: vec![],
        detail,
    }
}

/// A rig that waits but never certifies idleness: it says `Elapsed` where `T` says `Idle`.
/// The W0 arm of F0009's measurements: what waiting finds without the quiescence verdict.
#[derive(Clone)]
pub struct NoCertificate<T: Target>(pub T);

impl<T: Target> Target for NoCertificate<T> {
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
    fn views(&self) -> Result<Vec<View>, DriverError> {
        self.0.views()
    }
    fn fields(&self) -> Fields {
        self.0.fields()
    }
}

/// The testbed commit a measurement runs from (`9acb42b`, `9acb42b-dirty`), or `unknown`.
fn testbed_commit() -> String {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let Some(head) = git(&["rev-parse", "--short", "HEAD"]) else { return "unknown".into() };
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    if dirty { format!("{head}-dirty") } else { head }
}

/// Prints one result line of a measurement, with the testbed commit it ran from, and appends
/// it to the file `$MEASURE_OUT` names.
pub fn record(line: &Value) {
    use std::io::Write;
    let mut line = line.clone();
    line["testbed"] = Value::String(testbed_commit());
    let line = &line;
    println!("{line}");
    if let Some(path) = std::env::var_os("MEASURE_OUT") {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("MEASURE_OUT opens");
        writeln!(f, "{line}").expect("MEASURE_OUT writes");
    }
}

/// The mutant labels a file of F0009's measurement holds (`eval/quiescence/labels-*.json`,
/// written before any run): each mutant's id and label.
pub fn labels(path: &std::path::Path) -> Vec<(u32, String)> {
    let text = std::fs::read_to_string(path).expect("the labels file reads");
    let all: Value = serde_json::from_str(&text).expect("the labels file is JSON");
    let id = |m: &Value| m["id"].as_u64().and_then(|id| u32::try_from(id).ok()).expect("an id");
    let label = |m: &Value| m["label"].as_str().expect("a label").to_owned();
    all["mutants"].as_array().expect("mutants").iter().map(|m| (id(m), label(m))).collect()
}
