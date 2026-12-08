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

/// A deliberate defect a worker can carry, for testing the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bug {
    /// S1: wakeups are coalesced per tick: a job enqueued while the worker sleeps does not
    /// wake it if the worker was already woken at the current tick.
    LostWakeup,
    /// S2: the failure that reaches [`MOST_FAILURES`] puts the job in backoff but arms no timer.
    RetryNotArmed,
    /// S3: after a job fails, the worker sleeps until a retry timer fires, though jobs are
    /// still queued.
    StopsEarly,
    /// S4: re-enqueueing a job that waits for its retry drops its timer before the request is
    /// refused.
    LostTimer,
    /// L1: a retry starts the job afresh: its failure count is forgotten and the luck is
    /// reseeded from the job number, so a job whose first draw is unlucky fails forever.
    NeverGivesUp,
}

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
    /// The tick at which the worker was last woken.
    woke_at: Option<u64>,
    bug: Option<Bug>,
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
            woke_at: None,
            bug: None,
        }
    }

    /// A worker like [`Worker::new`] that carries `bug`.
    pub fn with_bug(seed: u64, bug: Bug) -> Worker {
        Worker {
            bug: Some(bug),
            ..Worker::new(seed)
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
        if self.bug == Some(Bug::LostTimer) {
            crate::mutant::reach(); // F0009 item 6: the bug's deviation runs.
            // A fresh submission supersedes any stale retry timer.
            self.timers.remove(&job);
        }
        if self.knows(job) {
            return false;
        }
        self.queue.push_back(job);
        if self.bug == Some(Bug::LostWakeup) && self.woke_at == Some(self.clock) {
            crate::mutant::reach(); // F0009 item 6: the bug's deviation runs.
            // Already woken this tick: one wakeup is enough.
            return true;
        }
        self.wake();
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
        let event = if failures < MOST_FAILURES && self.unlucky() {
            self.fail(job)
        } else {
            self.finish(job)
        };
        if self.bug == Some(Bug::StopsEarly)
            && matches!(event, Event::Failed(_))
            && !self.queue.is_empty()
        {
            crate::mutant::reach(); // F0009 item 6: the bug's deviation runs.
            // Back off: sleep until the retry timer wakes us.
            self.awake = false;
        }
        event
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
        if self.bug == Some(Bug::RetryNotArmed) && *failures >= MOST_FAILURES {
            crate::mutant::reach(); // F0009 item 6: the bug's deviation runs.
            // Out of retries: the next run is its last, so no timer is needed.
            return Event::Failed(job);
        }
        self.timers.insert(job, self.clock + wait);
        Event::Failed(job)
    }

    /// `job`'s retry timer fired: it goes back in the queue and the worker wakes.
    fn fire(&mut self, job: Job) -> Event {
        self.timers.remove(&job);
        self.backoff.remove(&job);
        self.queue.push_back(job);
        self.wake();
        if self.bug == Some(Bug::NeverGivesUp) {
            crate::mutant::reach(); // F0009 item 6: the bug's deviation runs.
            // A retry is a fresh, reproducible attempt.
            self.failures.remove(&job);
            self.luck = u64::from(job);
        }
        Event::Retried(job)
    }

    fn wake(&mut self) {
        self.awake = true;
        self.woke_at = Some(self.clock);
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

    /// Steps `w` until it has nothing to do or `limit` steps have run; the events, in order.
    fn drain(w: &mut Worker, limit: usize) -> Vec<Event> {
        let mut events = Vec::new();
        while events.len() < limit {
            let Some(event) = w.step() else { break };
            events.push(event);
        }
        events
    }

    /// S1: job 0 runs to the end, then job 1 arrives at the same tick: is it left unrun?
    fn lost_wakeup(mut w: Worker) -> bool {
        w.enqueue(0);
        drain(&mut w, 100);
        w.enqueue(1);
        drain(&mut w, 100);
        w.idle() && !w.done().contains(&1)
    }

    /// S2: one job, run to the end: does it stay in backoff without a timer?
    fn retry_not_armed(mut w: Worker) -> bool {
        w.enqueue(0);
        drain(&mut w, 100);
        w.idle() && w.backoff().contains(&0)
    }

    /// S3: three jobs: does the worker ever let the clock run to a retry while jobs are
    /// queued and none runs?
    fn stops_early(mut w: Worker) -> bool {
        for job in 0..3 {
            w.enqueue(job);
        }
        let mut stopped = false;
        for _ in 0..100 {
            let queued = !w.queue().is_empty() && w.running().is_none();
            match w.step() {
                Some(Event::Retried(_)) if queued => stopped = true,
                Some(_) => {}
                None => break,
            }
        }
        stopped
    }

    /// S4: after job 0's first failure, the client submits it again: is it left waiting
    /// for a retry that never comes?
    fn lost_timer(mut w: Worker) -> bool {
        w.enqueue(0);
        assert_eq!(w.step(), Some(Event::Started(0)));
        if w.step() != Some(Event::Failed(0)) {
            return false;
        }
        assert!(!w.enqueue(0), "a known job is refused");
        drain(&mut w, 100);
        w.idle() && w.backoff().contains(&0)
    }

    /// L1: one job: does it still fail after many runs?
    fn never_gives_up(mut w: Worker, job: Job) -> bool {
        w.enqueue(job);
        let events = drain(&mut w, 1000);
        let failures = events.iter().filter(|e| **e == Event::Failed(job)).count();
        failures > 300 && !w.done().contains(&job)
    }

    #[test]
    fn s1_a_job_enqueued_at_the_tick_of_the_last_wakeup_is_never_run() {
        assert!(lost_wakeup(Worker::with_bug(1, Bug::LostWakeup)));
        // Enqueued before the worker sleeps, jobs are run.
        let mut w = Worker::with_bug(1, Bug::LostWakeup);
        w.enqueue(0);
        w.enqueue(1);
        drain(&mut w, 100);
        assert_eq!(w.done().len(), 2);
    }

    #[test]
    fn s2_a_job_failing_for_the_last_time_waits_forever() {
        let seeds: Vec<u64> = (0..50)
            .filter(|&seed| retry_not_armed(Worker::with_bug(seed, Bug::RetryNotArmed)))
            .collect();
        assert!(!seeds.is_empty());
        assert!(seeds.len() < 50, "some seeds never fail twice");
    }

    #[test]
    fn s3_after_a_failure_the_worker_ignores_its_queue_until_a_retry() {
        let seeds: Vec<u64> = (0..50)
            .filter(|&seed| stops_early(Worker::with_bug(seed, Bug::StopsEarly)))
            .collect();
        assert!(!seeds.is_empty());
        assert!(seeds.len() < 50, "some seeds never fail with jobs queued");
    }

    #[test]
    fn s4_resubmitting_a_job_in_backoff_drops_its_timer() {
        let seeds: Vec<u64> = (0..50)
            .filter(|&seed| lost_timer(Worker::with_bug(seed, Bug::LostTimer)))
            .collect();
        assert!(!seeds.is_empty());
        assert!(seeds.len() < 50, "some seeds never fail job 0");
    }

    #[test]
    fn l1_a_retried_job_can_fail_forever() {
        let jobs: Vec<Job> = (0..=Job::MAX)
            .filter(|&job| {
                (0..50).any(|seed| never_gives_up(Worker::with_bug(seed, Bug::NeverGivesUp), job))
            })
            .collect();
        assert!(jobs.contains(&0));
        assert!(jobs.len() < 256, "some jobs succeed on retry");
    }

    #[test]
    fn a_worker_without_a_bug_is_unaffected() {
        for seed in 0..50 {
            assert!(!lost_wakeup(Worker::new(seed)), "seed {seed}");
            assert!(!retry_not_armed(Worker::new(seed)), "seed {seed}");
            assert!(!stops_early(Worker::new(seed)), "seed {seed}");
            assert!(!lost_timer(Worker::new(seed)), "seed {seed}");
            for job in 0..=Job::MAX {
                assert!(
                    !never_gives_up(Worker::new(seed), job),
                    "seed {seed} job {job}"
                );
            }
        }
    }
}
