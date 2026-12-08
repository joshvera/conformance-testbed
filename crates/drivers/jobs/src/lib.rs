//! A rig for `consensus::jobs` against `specs/jobs/jobs.spock` (F0009).
//!
//! A test gives jobs (`Jobs::enqueue`); the worker's other steps are its own. In [`Mode::Waits`]
//! the rig lets the worker take them, one per [`Target::wait`], and certifies it idle when
//! `Worker::step` has nothing to do: the worker runs on a virtual clock and nothing else
//! moves it, so its idleness is a fact. In [`Mode::Drives`], the way every other testbed rig
//! works today, the test gives the worker's steps too and the rig forces them, whatever the
//! worker would have done: the baseline quiescence is measured against.

use consensus::jobs::Job;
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

/// A worker the rig drives: each copy of the worker ([`consensus::jobs`],
/// [`consensus::jobs_v2`], [`consensus::jobs_m`]) has the same API and its own bugs.
pub trait Queue: Clone {
    fn enqueue(&mut self, job: Job) -> bool;
    /// The worker's next step, by the model's action name; `None` when it does nothing.
    fn step(&mut self) -> Option<&'static str>;
    /// The rig's hooks for arm D, which gives the worker's own steps. A worker without them
    /// (`jobs_m`, whose mutants leave them out) refuses each, so arm D can't run on it.
    fn force_start(&mut self) -> bool {
        false
    }
    fn force_finish(&mut self) -> bool {
        false
    }
    fn force_fail(&mut self) -> bool {
        false
    }
    fn force_retry(&mut self) -> bool {
        false
    }
    fn queue(&self) -> Vec<Job>;
    fn running(&self) -> Option<Job>;
    fn backoff(&self) -> Vec<Job>;
    fn done(&self) -> Vec<Job>;
}

macro_rules! queue {
    ($worker:ty, $event:ident, forced) => {
        queue!($worker, $event, {
            fn force_start(&mut self) -> bool {
                self.force_start()
            }
            fn force_finish(&mut self) -> bool {
                self.force_finish()
            }
            fn force_fail(&mut self) -> bool {
                self.force_fail()
            }
            fn force_retry(&mut self) -> bool {
                self.force_retry()
            }
        });
    };
    ($worker:ty, $event:ident) => {
        queue!($worker, $event, {});
    };
    ($worker:ty, $event:ident, { $($forced:item)* }) => {
        impl Queue for $worker {
            $($forced)*
            fn enqueue(&mut self, job: Job) -> bool {
                self.enqueue(job)
            }
            fn step(&mut self) -> Option<&'static str> {
                Some(match self.step()? {
                    $event::Started(_) => "Jobs::start",
                    $event::Finished(_) => "Jobs::finish",
                    $event::Failed(_) => "Jobs::fail",
                    $event::Retried(_) => "Jobs::retry",
                })
            }
            fn queue(&self) -> Vec<Job> {
                self.queue().into_iter().collect()
            }
            fn running(&self) -> Option<Job> {
                self.running()
            }
            fn backoff(&self) -> Vec<Job> {
                self.backoff().iter().copied().collect()
            }
            fn done(&self) -> Vec<Job> {
                self.done().iter().copied().collect()
            }
        }
    };
}

use consensus::jobs::Event as Event1;
use consensus::jobs_m::Event as Event3;
use consensus::jobs_v2::Event as Event2;
queue!(consensus::jobs::Worker, Event1, forced);
queue!(consensus::jobs_v2::Worker, Event2, forced);
queue!(consensus::jobs_m::Worker, Event3);

#[derive(Clone)]
pub struct Rig<W: Queue = consensus::jobs::Worker> {
    pub worker: W,
    pub mode: Mode,
}

impl<W: Queue> Rig<W> {
    pub fn new(worker: W, mode: Mode) -> Rig<W> {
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

impl<W: Queue> Target for Rig<W> {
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
            "backoff": names(w.backoff())?,
            "done": names(w.done())?,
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
        // `None` is idle whatever the worker thinks: on a virtual clock nothing else will move
        // it, so a worker with work it doesn't do (a lost timer, a missed wakeup) stays put.
        Ok(match self.worker.step() {
            Some(action) => Waited::Stepped(Input { action: action.into(), args: json!([]) }),
            None => Waited::Idle,
        })
    }
}
