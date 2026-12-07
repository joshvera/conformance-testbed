//! A rig for `consensus::jobs` against `specs/jobs/jobs.spock` (F0009).
//!
//! A test gives jobs (`Jobs::enqueue`); the worker's other steps are its own. In [`Mode::Waits`]
//! the rig lets the worker take them, one per [`Target::wait`], and certifies it idle when
//! [`Worker::step`] has nothing to do: the worker runs on a virtual clock and nothing else
//! moves it, so its idleness is a fact. In [`Mode::Drives`], the way every other testbed rig
//! works today, the test gives the worker's steps too and the rig forces them, whatever the
//! worker would have done: the baseline quiescence is measured against.

use consensus::jobs::{Event, Job, Worker};
use harness::{Applied, DriverError, Input, Target, Waited};
use serde_json::{Value, json};

/// The model's jobs, by number: `type Job = {a, b, c}`.
pub const JOBS: [&str; 3] = ["a", "b", "c"];

/// The worker's own actions.
pub const OWN: [&str; 4] = ["Jobs::start", "Jobs::finish", "Jobs::fail", "Jobs::retry"];

/// How the rig treats the worker's own steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Waits for them (F0009).
    Waits,
    /// Gives them, as inputs the rig forces.
    Drives,
}

#[derive(Clone)]
pub struct Rig {
    pub worker: Worker,
    pub mode: Mode,
}

impl Rig {
    pub fn new(worker: Worker, mode: Mode) -> Rig {
        Rig { worker, mode }
    }
}

fn job(args: &Value) -> Result<Job, DriverError> {
    let name = args.get(0).and_then(Value::as_str).unwrap_or_default();
    JOBS.iter()
        .position(|j| *j == name)
        .map(|j| j as Job)
        .ok_or_else(|| DriverError::Broken(format!("no job {args}")))
}

fn name(job: Job) -> Result<&'static str, DriverError> {
    JOBS.get(job as usize)
        .copied()
        .ok_or_else(|| DriverError::Unmodelled(format!("job {job}, outside the model's")))
}

fn names(jobs: impl IntoIterator<Item = Job>) -> Result<Value, DriverError> {
    let mut all = jobs.into_iter().map(name).collect::<Result<Vec<_>, _>>()?;
    all.sort();
    Ok(json!(all))
}

impl Target for Rig {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        let took = |ok: bool, why: &str| {
            if ok { Applied::Took } else { Applied::Refused(why.into()) }
        };
        let w = &mut self.worker;
        Ok(match (input.action.as_str(), self.mode) {
            ("Jobs::enqueue", _) => took(w.enqueue(job(&input.args)?), "a job it knows"),
            (own, Mode::Waits) if OWN.contains(&own) => {
                return Err(DriverError::Broken(format!("{own} is the worker's own: wait for it")));
            }
            ("Jobs::start", Mode::Drives) => took(w.force_start(), "nothing to start"),
            ("Jobs::finish", Mode::Drives) => took(w.force_finish(), "nothing running"),
            ("Jobs::fail", Mode::Drives) => took(w.force_fail(), "nothing running"),
            ("Jobs::retry", Mode::Drives) => took(w.force_retry(), "nothing to retry"),
            (other, _) => Applied::Unsupported(format!("no action {other}")),
        })
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let w = &self.worker;
        Ok(json!({
            "queue": names(w.queue())?,
            "running": w.running().map(name).transpose()?,
            "backoff": names(w.backoff().iter().copied())?,
            "done": names(w.done().iter().copied())?,
        }))
    }

    fn own(&self) -> &'static [&'static str] {
        match self.mode {
            Mode::Waits => &OWN,
            Mode::Drives => &[],
        }
    }

    fn wait(&mut self) -> Result<Waited, DriverError> {
        if self.mode == Mode::Drives {
            return Ok(Waited::Unsupported);
        }
        let step = |action: &str| Waited::Stepped(Input { action: action.into(), args: json!([]) });
        Ok(match self.worker.step() {
            Some(Event::Started(_)) => step("Jobs::start"),
            Some(Event::Finished(_)) => step("Jobs::finish"),
            Some(Event::Failed(_)) => step("Jobs::fail"),
            Some(Event::Retried(_)) => step("Jobs::retry"),
            None if self.worker.idle() => Waited::Idle,
            // A worker with work it doesn't do, and no step it will take: a timer it lost
            // or a wakeup it missed. Nothing will move it, so it is idle all the same.
            None => Waited::Idle,
        })
    }
}
