//! A job queue with one worker on a virtual clock (`specs/jobs/jobs.spock`).
//!
//! The second copy of [`crate::jobs`], for the second set of blind bugs (`specs/jobs/PREREG.md`,
//! v2): a fresh copy of the clean worker, so the bugs' author sees no earlier bug.
//!
//! A client enqueues jobs. The worker runs them one at a time: it starts the job at the front
//! of the queue, and the job finishes or fails. A failed job is retried after a backoff: the
//! worker arms a timer, and when the timer fires the job goes back in the queue. The worker
//! sleeps when it has nothing to run and wakes when a job arrives or a timer fires.
//!
//! Nothing runs by itself: [`Worker::step`] runs the worker's next step, advancing the clock
//! to the next timer when nothing is runnable now, and says what it did, or `None` when the
//! worker has nothing left to do until a client gives it a job. That makes the worker
//! deterministic and its idleness a fact a test can ask about ([`Worker::idle`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// A job, by number.
pub type Job = u8;

/// How long a failed job waits, per failure so far, in ticks.
pub const BACKOFF: u64 = 10;

/// How many times a job may fail; after that it finishes.
pub const MOST_FAILURES: u32 = 2;

/// What one step of the worker did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Started(Job),
    Finished(Job),
    Failed(Job),
    Retried(Job),
}

#[derive(Clone, Debug)]
pub struct Worker {
    /// The virtual clock, in ticks.
    clock: u64,
    queue: VecDeque<Job>,
    running: Option<Job>,
    /// Failed jobs waiting for their retry.
    backoff: BTreeSet<Job>,
    /// Armed retry timers: when each fires, by job.
    timers: BTreeMap<Job, u64>,
    done: BTreeSet<Job>,
    /// Whether the worker is scheduled to look at its queue.
    awake: bool,
    failures: BTreeMap<Job, u32>,
    /// Decides whether a run fails: a xorshift state.
    luck: u64,
}

impl Worker {
    /// A worker with an empty queue, whose jobs fail as `seed` decides.
    pub fn new(seed: u64) -> Worker {
        Worker {
            clock: 0,
            queue: VecDeque::new(),
            running: None,
            backoff: BTreeSet::new(),
            timers: BTreeMap::new(),
            done: BTreeSet::new(),
            awake: false,
            failures: BTreeMap::new(),
            luck: seed | 1,
        }
    }

    /// Whether the worker has heard of `job`: queued, running, waiting to retry, or done.
    pub fn knows(&self, job: Job) -> bool {
        self.queue.contains(&job)
            || self.running == Some(job)
            || self.backoff.contains(&job)
            || self.done.contains(&job)
    }

    /// Takes a client's job, unless the worker knows it already. Wakes the worker.
    pub fn enqueue(&mut self, job: Job) -> bool {
        if self.knows(job) {
            return false;
        }
        self.queue.push_back(job);
        self.awake = true;
        true
    }

    /// Runs the worker's next step: ends the running job, starts the next queued one, or,
    /// with nothing runnable now, waits for the next timer and retries its job. `None` when
    /// the worker has nothing to do until a client gives it a job.
    pub fn step(&mut self) -> Option<Event> {
        if let Some(job) = self.running.take() {
            return Some(self.end(job));
        }
        if self.awake {
            if let Some(job) = self.queue.pop_front() {
                self.running = Some(job);
                return Some(Event::Started(job));
            }
            self.awake = false;
        }
        let (&job, &at) = self.timers.iter().min_by_key(|(_, at)| **at)?;
        self.clock = self.clock.max(at);
        Some(self.fire(job))
    }

    /// Whether [`Worker::step`] would do nothing: no running job, no queued job the worker
    /// will look at, no armed timer.
    pub fn idle(&self) -> bool {
        self.running.is_none() && !(self.awake && !self.queue.is_empty()) && self.timers.is_empty()
    }

    /// Ends `job`, which was running: it fails while its luck says so and it has failed fewer
    /// than [`MOST_FAILURES`] times, and finishes otherwise.
    fn end(&mut self, job: Job) -> Event {
        let failures = self.failures.get(&job).copied().unwrap_or(0);
        if failures < MOST_FAILURES && self.unlucky() {
            self.fail(job)
        } else {
            self.finish(job)
        }
    }

    fn finish(&mut self, job: Job) -> Event {
        self.done.insert(job);
        Event::Finished(job)
    }

    fn fail(&mut self, job: Job) -> Event {
        let failures = self.failures.entry(job).or_insert(0);
        *failures += 1;
        let wait = BACKOFF * u64::from(*failures);
        self.backoff.insert(job);
        self.timers.insert(job, self.clock + wait);
        Event::Failed(job)
    }

    /// `job`'s retry timer fired: it goes back in the queue and the worker wakes.
    fn fire(&mut self, job: Job) -> Event {
        self.timers.remove(&job);
        self.backoff.remove(&job);
        self.queue.push_back(job);
        self.awake = true;
        Event::Retried(job)
    }

    /// One in three.
    fn unlucky(&mut self) -> bool {
        let mut x = self.luck;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.luck = x;
        x.is_multiple_of(3)
    }

    // A test that drives every step forces them, whatever the worker would have done.

    /// Starts the job at the front of the queue, if none runs.
    pub fn force_start(&mut self) -> bool {
        if self.running.is_some() {
            return false;
        }
        let Some(job) = self.queue.pop_front() else {
            return false;
        };
        self.running = Some(job);
        true
    }

    /// Finishes the running job.
    pub fn force_finish(&mut self) -> bool {
        let Some(job) = self.running.take() else {
            return false;
        };
        self.finish(job);
        true
    }

    /// Fails the running job.
    pub fn force_fail(&mut self) -> bool {
        let Some(job) = self.running.take() else {
            return false;
        };
        self.fail(job);
        true
    }

    /// Retries the job waiting longest, whether or not its timer is due.
    pub fn force_retry(&mut self) -> bool {
        let Some(&job) = self.backoff.iter().next() else {
            return false;
        };
        self.fire(job);
        true
    }

    pub fn queue(&self) -> BTreeSet<Job> {
        self.queue.iter().copied().collect()
    }

    pub fn running(&self) -> Option<Job> {
        self.running
    }

    pub fn backoff(&self) -> &BTreeSet<Job> {
        &self.backoff
    }

    pub fn done(&self) -> &BTreeSet<Job> {
        &self.done
    }

    pub fn clock(&self) -> u64 {
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_job_ends_done_and_the_worker_goes_idle() {
        for seed in 0..50 {
            let mut w = Worker::new(seed);
            assert!(w.idle());
            for job in 0..3 {
                assert!(w.enqueue(job));
            }
            assert!(!w.enqueue(1), "a known job is refused");
            let mut steps = 0;
            while w.step().is_some() {
                steps += 1;
                assert!(steps < 100, "seed {seed} never settles");
            }
            assert!(w.idle());
            assert_eq!(w.done().len(), 3, "seed {seed}");
        }
    }
}
