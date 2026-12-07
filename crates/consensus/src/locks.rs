//! A lock manager for two-phase locking: shared and exclusive locks, upgrades, FIFO wait
//! queues without barging, and a deadlock breaker that aborts the youngest transaction on
//! a waits-for cycle. Single-threaded and sans-IO: a request that can't be granted parks
//! its transaction in the lock's queue, and the caller learns who a release woke.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Shared,
    Exclusive,
}

/// Why a request was refused. A refused request changes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The transaction is parked in a queue and can't ask for anything.
    Waiting,
    /// The transaction already holds the lock.
    AlreadyHeld,
    /// A NOWAIT request that would have to wait.
    WouldWait,
    /// An upgrade of a lock the transaction doesn't hold shared.
    NotShared,
    /// A commit of a transaction that holds nothing.
    HoldsNothing,
    /// An abort of a transaction that isn't the youngest on a waits-for cycle.
    NotAVictim,
}

/// What became of a granted or parked request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Granted,
    Parked,
}

#[derive(Clone, Debug, Default)]
pub struct Lock {
    holders: BTreeMap<u32, Mode>,
    queue: VecDeque<(u32, Mode)>,
}

impl Lock {
    pub fn holders(&self) -> &BTreeMap<u32, Mode> {
        &self.holders
    }

    pub fn queue(&self) -> impl Iterator<Item = &(u32, Mode)> {
        self.queue.iter()
    }

    /// Whether `t` could hold `m` beside the other holders.
    fn fits(&self, t: u32, m: Mode) -> bool {
        self.holders
            .iter()
            .all(|(&u, &h)| u == t || (m == Mode::Shared && h == Mode::Shared))
    }

    /// Grants from the front of the queue while the front fits; returns who woke.
    fn wake(&mut self) -> Vec<u32> {
        let mut woke = vec![];
        while let Some(&(t, m)) = self.queue.front() {
            if !self.fits(t, m) {
                break;
            }
            self.queue.pop_front();
            self.holders.insert(t, m);
            woke.push(t);
        }
        woke
    }
}

#[derive(Clone, Debug)]
pub struct Manager {
    locks: Vec<Lock>,
    /// The lock each parked transaction waits on.
    parked: BTreeMap<u32, usize>,
}

impl Manager {
    pub fn new(resources: usize) -> Manager {
        Manager {
            locks: vec![Lock::default(); resources],
            parked: BTreeMap::new(),
        }
    }

    pub fn lock_state(&self, r: usize) -> &Lock {
        &self.locks[r]
    }

    pub fn lock(&mut self, t: u32, r: usize, m: Mode) -> Result<Outcome, Refusal> {
        if self.parked.contains_key(&t) {
            return Err(Refusal::Waiting);
        }
        let lock = &mut self.locks[r];
        if lock.holders.contains_key(&t) {
            return Err(Refusal::AlreadyHeld);
        }
        if lock.queue.is_empty() && lock.fits(t, m) {
            lock.holders.insert(t, m);
            return Ok(Outcome::Granted);
        }
        lock.queue.push_back((t, m));
        self.parked.insert(t, r);
        Ok(Outcome::Parked)
    }

    /// NOWAIT: grants at once, or refuses without queueing.
    pub fn try_lock(&mut self, t: u32, r: usize, m: Mode) -> Result<Outcome, Refusal> {
        if self.parked.contains_key(&t) {
            return Err(Refusal::Waiting);
        }
        let lock = &mut self.locks[r];
        if lock.holders.contains_key(&t) {
            return Err(Refusal::AlreadyHeld);
        }
        if !lock.queue.is_empty() || !lock.fits(t, m) {
            return Err(Refusal::WouldWait);
        }
        lock.holders.insert(t, m);
        Ok(Outcome::Granted)
    }

    /// Shared to exclusive. An upgrade that must wait goes to the front of the queue.
    pub fn upgrade(&mut self, t: u32, r: usize) -> Result<Outcome, Refusal> {
        if self.parked.contains_key(&t) {
            return Err(Refusal::Waiting);
        }
        let lock = &mut self.locks[r];
        if lock.holders.get(&t) != Some(&Mode::Shared) {
            return Err(Refusal::NotShared);
        }
        if lock.holders.len() == 1 {
            lock.holders.insert(t, Mode::Exclusive);
            return Ok(Outcome::Granted);
        }
        lock.queue.push_front((t, Mode::Exclusive));
        self.parked.insert(t, r);
        Ok(Outcome::Parked)
    }

    /// Releases every lock `t` holds; returns the transactions that woke.
    pub fn commit(&mut self, t: u32) -> Result<Vec<u32>, Refusal> {
        if self.parked.contains_key(&t) {
            return Err(Refusal::Waiting);
        }
        if !self.locks.iter().any(|l| l.holders.contains_key(&t)) {
            return Err(Refusal::HoldsNothing);
        }
        Ok(self.leave(t))
    }

    /// Aborts `t` if it waits on a cycle and is the youngest transaction on it.
    pub fn break_deadlock(&mut self, t: u32) -> Result<Vec<u32>, Refusal> {
        let cycle = self.cycle_through(t);
        if cycle.is_empty() || cycle.iter().any(|&u| u > t) {
            return Err(Refusal::NotAVictim);
        }
        Ok(self.leave(t))
    }

    /// Drops `t` from every lock, as holder and as waiter, and wakes each queue.
    fn leave(&mut self, t: u32) -> Vec<u32> {
        self.parked.remove(&t);
        let mut woke = vec![];
        for lock in &mut self.locks {
            lock.holders.remove(&t);
            lock.queue.retain(|&(u, _)| u != t);
            woke.extend(lock.wake());
        }
        for u in &woke {
            self.parked.remove(u);
        }
        woke
    }

    /// Whom `t` waits for: the other holders of the lock it is parked on.
    fn waits_for(&self, t: u32) -> Vec<u32> {
        match self.parked.get(&t) {
            Some(&r) => self.locks[r]
                .holders
                .keys()
                .copied()
                .filter(|&u| u != t)
                .collect(),
            None => vec![],
        }
    }

    fn reachable(&self, from: u32) -> BTreeSet<u32> {
        let mut seen = BTreeSet::new();
        let mut todo = self.waits_for(from);
        while let Some(u) = todo.pop() {
            if seen.insert(u) {
                todo.extend(self.waits_for(u));
            }
        }
        seen
    }

    /// The transactions on a waits-for cycle through `t` (its strongly connected
    /// component), or none when `t` is on no cycle.
    fn cycle_through(&self, t: u32) -> BTreeSet<u32> {
        let ahead = self.reachable(t);
        if !ahead.contains(&t) {
            return BTreeSet::new();
        }
        ahead
            .into_iter()
            .filter(|&u| self.reachable(u).contains(&t))
            .collect()
    }
}
