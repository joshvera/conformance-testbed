//! A job queue with one worker on a virtual clock (`specs/jobs/jobs.spock`).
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

/// A deliberate defect, for testing that conformance checks catch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bug {
    /// Lost wakeup: wakeups are coalesced per clock tick, so a job enqueued at the same tick
    /// as the worker's last wakeup, after the worker went back to sleep, does not wake it.
    S1,
    /// Retry not armed: on a job's last allowed failure the worker records it as waiting for
    /// a retry but skips arming the timer (an off-by-one on the failure limit).
    S2,
    /// Stops early: after a job fails, the worker sleeps until the retry timer, ignoring the
    /// other jobs still queued.
    S3,
    /// Lost timer: a client re-enqueuing a job that waits for its retry cancels the retry
    /// timer before the duplicate check refuses the job, which stays waiting.
    S4,
    /// Never gives up failing: a job that has used up its failures is treated as failing
    /// instead of finishing, so it fails and retries forever.
    L1,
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
    /// The clock tick of the worker's last wakeup.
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

    /// Like [`Worker::new`], with `bug`.
    pub fn with_bug(seed: u64, bug: Bug) -> Worker {
        Worker { bug: Some(bug), ..Worker::new(seed) }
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
        if self.bug == Some(Bug::S4) {
            // The client's request supersedes a pending retry.
            self.timers.remove(&job);
        }
        if self.knows(job) {
            return false;
        }
        self.queue.push_back(job);
        if self.bug == Some(Bug::S1) && self.woke_at == Some(self.clock) {
            // Already woken this tick.
            return true;
        }
        self.wake();
        true
    }

    fn wake(&mut self) {
        self.woke_at = Some(self.clock);
        self.awake = true;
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
        if self.bug == Some(Bug::L1) && failures >= MOST_FAILURES {
            // An exhausted job counts as failing.
            return self.fail(job);
        }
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
        let failures = *failures;
        let wait = BACKOFF * u64::from(failures);
        self.backoff.insert(job);
        if !(self.bug == Some(Bug::S2) && failures >= MOST_FAILURES) {
            self.timers.insert(job, self.clock + wait);
        }
        if self.bug == Some(Bug::S3) {
            // Nothing to do until the retry.
            self.awake = false;
        }
        Event::Failed(job)
    }

    /// `job`'s retry timer fired: it goes back in the queue and the worker wakes.
    fn fire(&mut self, job: Job) -> Event {
        self.timers.remove(&job);
        self.backoff.remove(&job);
        self.queue.push_back(job);
        self.wake();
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

    /// Steps until `step` returns `None` or `limit` steps ran; returns the events.
    fn run(w: &mut Worker, limit: usize) -> Vec<Event> {
        let mut events = Vec::new();
        while events.len() < limit {
            match w.step() {
                Some(e) => events.push(e),
                None => break,
            }
        }
        events
    }

    /// Enqueues a job after the worker drained its queue at the same tick it woke.
    fn s1_scenario(w: &mut Worker) -> bool {
        w.enqueue(0);
        run(w, 100);
        w.enqueue(1);
        run(w, 100);
        w.done().contains(&1)
    }

    /// Two jobs, run to the end; whether all of them got done.
    fn all_done(w: &mut Worker) -> bool {
        w.enqueue(0);
        w.enqueue(1);
        run(w, 100);
        w.done().len() == 2
    }

    /// Whether, after a job fails with another queued, the worker starts the queued one.
    fn starts_after_failure(w: &mut Worker) -> Option<bool> {
        w.enqueue(0);
        w.enqueue(1);
        let events = run(w, 100);
        let i = events.iter().position(|e| *e == Event::Failed(0))?;
        Some(events.get(i + 1) == Some(&Event::Started(1)))
    }

    /// Fails job 0 once, then re-enqueues it; whether it still gets done.
    fn reenqueue_during_backoff(w: &mut Worker) -> Option<bool> {
        w.enqueue(0);
        assert_eq!(w.step(), Some(Event::Started(0)));
        if w.step() != Some(Event::Failed(0)) {
            return None;
        }
        assert!(!w.enqueue(0));
        run(w, 100);
        Some(w.done().contains(&0))
    }

    #[test]
    fn s1_lost_wakeup() {
        let mut w = Worker::with_bug(1, Bug::S1);
        assert!(!s1_scenario(&mut w));
        assert!(w.queue().contains(&1) && w.step().is_none() && w.idle());
    }

    #[test]
    fn s2_retry_not_armed() {
        let seed = (0..200)
            .find(|&s| !all_done(&mut Worker::with_bug(s, Bug::S2)))
            .expect("some seed fails a job twice");
        let mut w = Worker::with_bug(seed, Bug::S2);
        all_done(&mut w);
        assert!(!w.backoff().is_empty() && w.idle());
        // A seed whose jobs never fail twice is unaffected.
        assert!((0..200).any(|s| all_done(&mut Worker::with_bug(s, Bug::S2))));
    }

    #[test]
    fn s3_stops_early() {
        let seed = (0..200)
            .find(|&s| starts_after_failure(&mut Worker::with_bug(s, Bug::S3)) == Some(false))
            .expect("some seed fails job 0 with job 1 queued");
        assert_eq!(starts_after_failure(&mut Worker::new(seed)), Some(true));
        // The worker does eventually get to every job via the retry timer.
        assert!(all_done(&mut Worker::with_bug(seed, Bug::S3)));
    }

    #[test]
    fn s4_lost_timer() {
        let seed = (0..200)
            .find(|&s| reenqueue_during_backoff(&mut Worker::with_bug(s, Bug::S4)).is_some())
            .expect("some seed fails job 0 first");
        let mut w = Worker::with_bug(seed, Bug::S4);
        assert_eq!(reenqueue_during_backoff(&mut w), Some(false));
        assert!(w.backoff().contains(&0) && w.idle());
    }

    #[test]
    fn l1_never_gives_up() {
        let seed = (0..200)
            .find(|&s| !all_done(&mut Worker::with_bug(s, Bug::L1)))
            .expect("some seed fails a job twice");
        let mut w = Worker::with_bug(seed, Bug::L1);
        w.enqueue(0);
        w.enqueue(1);
        let events = run(&mut w, 1000);
        assert_eq!(events.len(), 1000, "never settles");
        let failed = events.iter().filter(|e| matches!(e, Event::Failed(_))).count();
        assert!(failed > 100);
    }

    #[test]
    fn new_is_unaffected() {
        assert!(s1_scenario(&mut Worker::new(1)));
        for seed in 0..200 {
            assert!(all_done(&mut Worker::new(seed)), "seed {seed}");
            assert_ne!(starts_after_failure(&mut Worker::new(seed)), Some(false));
            assert_ne!(reenqueue_during_backoff(&mut Worker::new(seed)), Some(false));
        }
    }
}
