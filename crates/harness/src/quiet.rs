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

use crate::session::{Checker, Holds};
use crate::{Failure, Input, Kind, Run, RunError, Target, Traced, Verdict, Waited, judge};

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
    /// Idle waits where the run could be in more than one state: how often the frontier, not
    /// the observation, decides.
    pub several: usize,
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
    Several,
}

static WAITS: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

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
        several: n(Ended::Several),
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
                let owes = checker.owes()?;
                if owes.candidates > 1 {
                    count(Ended::Several);
                }
                match owes.holds {
                    Holds::All => {
                        count(Ended::Quiescent);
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
                match checker.owes()?.holds {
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
        Traced::Diverges {
            whys,
            fields,
            differences,
            report,
            ..
        } => (Kind::Diverged, whys, fields, differences, report),
        Traced::Violated { name, report, .. } => (
            Kind::Violated(name),
            Default::default(),
            Default::default(),
            vec![],
            report,
        ),
        Traced::Matches { .. } => unreachable!("a branch line fails"),
    };
    let detail = format!(
        "the system took {} {} by itself after step {at}: {report}",
        input.action, input.args
    );
    Failure {
        kind,
        at,
        trigger: input,
        probe: true,
        whys,
        fields,
        differences,
        detail,
    }
}

/// The failure of a system idle after `at` steps of the run, `last` the test's last input
/// before it (the run's, or the probe waited after), `taken` the own steps since, where every
/// state owes one of `obligations`. The signature carries the obligations, so two idle bugs
/// after the same input are told apart.
fn quiescent(
    at: usize,
    last: Option<Input>,
    taken: &[Input],
    obligations: Vec<String>,
) -> Failure {
    let trigger = last.unwrap_or_else(|| Input {
        action: "init".into(),
        args: serde_json::json!([]),
    });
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
