//! Waiting for a system's own steps, and the quiescence verdict (F0009).
//!
//! A rig whose model says which inputs it gives (`driven`) leaves the system's other actions
//! to the system. At each state a run reaches, the harness waits on a copy of the system:
//! each own step it takes is a line `spock trace` checks, as any step is, until the system
//! says it is idle, nothing comes, or it has taken [`MOST`] steps. If it is idle where the
//! model's fairness says it owes a step of its own in every state it could be in, no fair
//! behavior of the model stays put there: the run fails with [`Kind::Quiescent`]. Where the
//! states disagree, or the rig can only say nothing came in time, the wait is inconclusive
//! and counted, never a failure. The copy is thrown away, so the run goes on as before.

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
}

static WAITS: [AtomicUsize; 6] = [const { AtomicUsize::new(0) }; 6];

/// How the waits in this process have ended so far.
pub fn counts() -> Counts {
    let n = |i: usize| WAITS[i].load(Ordering::Relaxed);
    Counts {
        waits: n(0),
        settled: n(1),
        quiescent: n(2),
        inconclusive: n(3),
        busy: n(4),
        unsupported: n(5),
    }
}

fn count(i: usize) {
    WAITS[i].fetch_add(1, Ordering::Relaxed);
}

/// Whether `target`'s system takes `action` by itself.
pub fn own<T: Target>(target: &T, action: &str) -> bool {
    target.own().contains(&action)
}

/// Waits on a copy of `target` after `run` (F0009): a failure if the system takes an own step
/// no behavior of the model takes, or is idle where the model owes one. `None` for a rig
/// with no own actions.
pub(crate) fn settle<T: Target>(
    target: &T,
    run: &Run,
    checker: &mut Checker,
) -> Result<Option<Verdict>, RunError> {
    if target.own().is_empty() {
        return Ok(None);
    }
    if let Some(failed) = checker.branch(run)? {
        return Ok(Some(judge(&run.inputs(), failed)));
    }
    count(0);
    let mut t = target.clone();
    let at = run.steps();
    let mut last = run.inputs().pop();
    let mut taken = 0;
    let verdict = loop {
        match t.wait()? {
            Waited::Stepped(input) => {
                let observed = t.observe()?;
                if let Some(failed) = checker.branch_line(&Run::line(&input, &observed))? {
                    break Some(Verdict::Fail(own_failure(failed, at, input)));
                }
                last = Some(input);
                taken += 1;
                if taken == MOST {
                    count(4);
                    break None;
                }
            }
            Waited::Idle => {
                let owes = checker.owes()?;
                match owes.holds {
                    Holds::All => {
                        count(2);
                        break Some(Verdict::Fail(quiescent(at, last, owes.obligations)));
                    }
                    Holds::Some => count(3),
                    Holds::None => count(1),
                }
                break None;
            }
            Waited::Elapsed => {
                // Weak fairness bounds no time: silence past a budget is never a failure.
                match checker.owes()?.holds {
                    Holds::None => count(1),
                    Holds::All | Holds::Some => count(3),
                }
                break None;
            }
            Waited::Unsupported => {
                count(5);
                break None;
            }
        }
    };
    checker.rewind()?;
    Ok(verdict)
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

/// The failure of a system idle after `at` steps of the run, `last` the last step before it
/// (the run's or its own), where every state owes one of `obligations`. The signature carries
/// the obligations, so two idle bugs after the same input are told apart.
fn quiescent(at: usize, last: Option<Input>, obligations: Vec<String>) -> Failure {
    let trigger = last.unwrap_or_else(|| Input {
        action: "init".into(),
        args: serde_json::json!([]),
    });
    let detail = format!(
        "after {} {} (step {at}) the system is idle, but in every state it could be in the \
         model's fairness says it owes a step of {}",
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
