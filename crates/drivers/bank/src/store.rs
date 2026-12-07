//! A bank store with a lock per account, used from many threads at once, and seeded bugs
//! that need two operations in flight to show.
//!
//! Every operation that changes or reads balances takes a ticket from one global counter
//! while it holds what makes it atomic: its linearization point. The tickets are the true
//! order, a debug-only record the experiment checks lane edges against. Nothing in a lane's
//! log or in `spock trace` reads them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// A balance may not go above this (the spec's `CAP`).
pub const CAP: i64 = 4;

/// A seeded bug in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bug {
    /// Correct: each operation holds every lock it needs from check to write.
    None,
    /// `deposit` reads the balance under the lock, lets go, and writes `read + n` later: two
    /// deposits in flight on one account lose one.
    LostUpdate,
    /// `transfer` checks `from`'s balance, lets go, and debits later: two transfers in
    /// flight from one account can overdraw it.
    Overdraft,
    /// `transfer` debits `from` under its lock, lets go, then credits `to` under its lock:
    /// an `audit` in between sees the money in neither account.
    TornTransfer,
    /// `transfer` reserves `n` of `from` in a pending count, applies, and releases it, but
    /// updates the count without a lock: two transfers in flight from one account can leak
    /// a reservation, and later transfers are refused (or allowed) wrongly. Balances stay
    /// right, so only a refusal shows it.
    LeakedHold,
}

impl Bug {
    pub const ALL: [Bug; 5] = [
        Bug::None,
        Bug::LostUpdate,
        Bug::Overdraft,
        Bug::TornTransfer,
        Bug::LeakedHold,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Bug::None => "none",
            Bug::LostUpdate => "lost_update",
            Bug::Overdraft => "overdraft",
            Bug::TornTransfer => "torn_transfer",
            Bug::LeakedHold => "leaked_hold",
        }
    }
}

/// What an operation did: its result, and its ticket when it took effect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done<T> {
    Took(T, u64),
    Refused(&'static str),
}

/// Delays that make operations overlap: how long an operation holds its locks, how long it
/// takes to return after letting go, and a bug's window between its check and its write.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub hold: Duration,
    pub post: Duration,
    pub window: Duration,
}

impl Timing {
    pub const NONE: Timing = Timing {
        hold: Duration::ZERO,
        post: Duration::ZERO,
        window: Duration::ZERO,
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

pub struct Store {
    bal: Vec<Mutex<i64>>,
    bug: Bug,
    tickets: AtomicU64,
    /// Amounts reserved by transfers in flight, per account (`LeakedHold`).
    pending: Vec<std::sync::atomic::AtomicI64>,
    /// Transfers between their debit and their credit (`TornTransfer`).
    torn: AtomicU64,
    /// Whether the seeded bug did something a correct store couldn't: a write over a change
    /// it didn't read, a balance outside `0..=CAP`, an audit inside a torn transfer.
    manifested: std::sync::atomic::AtomicBool,
}

impl Store {
    pub fn new(accounts: usize, bug: Bug) -> Store {
        Store {
            bal: (0..accounts).map(|_| Mutex::new(0)).collect(),
            bug,
            tickets: AtomicU64::new(1),
            torn: AtomicU64::new(0),
            pending: (0..accounts).map(|_| Default::default()).collect(),
            manifested: Default::default(),
        }
    }

    /// How many operations have taken effect.
    pub fn applied(&self) -> u64 {
        self.tickets.load(Ordering::SeqCst) - 1
    }

    pub fn manifested(&self) -> bool {
        self.manifested.load(Ordering::SeqCst)
            || self.pending.iter().any(|p| p.load(Ordering::SeqCst) != 0)
    }

    fn saw(&self, it: bool) {
        if it {
            self.manifested.store(true, Ordering::SeqCst);
        }
    }

    fn ticket(&self) -> u64 {
        self.tickets.fetch_add(1, Ordering::SeqCst)
    }

    /// Adds `n` to account `a`; returns its new balance.
    pub fn deposit(&self, a: usize, n: i64, t: Timing) -> Done<i64> {
        let done = if self.bug == Bug::LostUpdate {
            let read = *self.bal[a].lock().unwrap();
            if read + n > CAP {
                return self.after(Done::Refused("over the cap"), t);
            }
            pause(t.window);
            let mut bal = self.bal[a].lock().unwrap();
            self.saw(*bal != read);
            *bal = read + n;
            pause(t.hold);
            Done::Took(*bal, self.ticket())
        } else {
            let mut bal = self.bal[a].lock().unwrap();
            self.saw(self.torn.load(Ordering::SeqCst) > 0);
            if *bal + n > CAP {
                Done::Refused("over the cap")
            } else {
                *bal += n;
                pause(t.hold);
                Done::Took(*bal, self.ticket())
            }
        };
        self.after(done, t)
    }

    /// Moves `n` from `from` to `to`; returns both new balances.
    pub fn transfer(&self, from: usize, to: usize, n: i64, t: Timing) -> Done<(i64, i64)> {
        if from == to {
            return self.after(Done::Refused("same account"), t);
        }
        let done = match self.bug {
            Bug::Overdraft => {
                {
                    let (f, o) = self.both(from, to);
                    if *f < n || *o + n > CAP {
                        return self.after(Done::Refused("insufficient or over the cap"), t);
                    }
                }
                pause(t.window);
                let (mut f, mut o) = self.both(from, to);
                *f -= n;
                *o += n;
                self.saw(*f < 0 || *o > CAP);
                pause(t.hold);
                Done::Took((*f, *o), self.ticket())
            }
            Bug::TornTransfer => {
                {
                    let (f, o) = self.both(from, to);
                    self.saw(self.torn.load(Ordering::SeqCst) > 0);
                    if *f < n || *o + n > CAP {
                        return self.after(Done::Refused("insufficient or over the cap"), t);
                    }
                }
                let f = {
                    let mut f = self.bal[from].lock().unwrap();
                    *f -= n;
                    self.torn.fetch_add(1, Ordering::SeqCst);
                    *f
                };
                pause(t.window);
                let mut o = self.bal[to].lock().unwrap();
                *o += n;
                self.torn.fetch_sub(1, Ordering::SeqCst);
                pause(t.hold);
                // The credit is where the transfer completes; the debit showed before it.
                Done::Took((f, *o), self.ticket())
            }
            Bug::LeakedHold => {
                // Reserve, without a lock: read, wait, write.
                let p = self.pending[from].load(Ordering::SeqCst);
                pause(t.window);
                self.saw(self.pending[from].swap(p + n, Ordering::SeqCst) != p);
                let done = {
                    let (mut f, mut o) = self.both(from, to);
                    // Available is the balance less what other transfers hold.
                    let held = self.pending[from].load(Ordering::SeqCst) - n;
                    if *f - held < n || *o + n > CAP {
                        Done::Refused("insufficient or over the cap")
                    } else {
                        *f -= n;
                        *o += n;
                        pause(t.hold);
                        Done::Took((*f, *o), self.ticket())
                    }
                };
                // Release, the same way.
                let p = self.pending[from].load(Ordering::SeqCst);
                pause(t.window);
                self.saw(self.pending[from].swap(p - n, Ordering::SeqCst) != p);
                done
            }
            _ => {
                let (mut f, mut o) = self.both(from, to);
                if *f < n || *o + n > CAP {
                    Done::Refused("insufficient or over the cap")
                } else {
                    *f -= n;
                    *o += n;
                    pause(t.hold);
                    Done::Took((*f, *o), self.ticket())
                }
            }
        };
        self.after(done, t)
    }

    /// Every balance, read atomically under every lock.
    pub fn audit(&self, t: Timing) -> Done<Vec<i64>> {
        let done = {
            let guards: Vec<_> = self.bal.iter().map(|m| m.lock().unwrap()).collect();
            self.saw(self.torn.load(Ordering::SeqCst) > 0);
            pause(t.hold);
            Done::Took(guards.iter().map(|g| **g).collect(), self.ticket())
        };
        self.after(done, t)
    }

    /// Every balance under every lock, for the driver's `observe`: a read, not an operation,
    /// so it takes no ticket.
    pub fn snapshot(&self) -> Vec<i64> {
        let guards: Vec<_> = self.bal.iter().map(|m| m.lock().unwrap()).collect();
        guards.iter().map(|g| **g).collect()
    }

    /// Both accounts' locks, taken in account order so two transfers can't deadlock.
    fn both(
        &self,
        from: usize,
        to: usize,
    ) -> (
        std::sync::MutexGuard<'_, i64>,
        std::sync::MutexGuard<'_, i64>,
    ) {
        if from < to {
            let f = self.bal[from].lock().unwrap();
            let o = self.bal[to].lock().unwrap();
            (f, o)
        } else {
            let o = self.bal[to].lock().unwrap();
            let f = self.bal[from].lock().unwrap();
            (f, o)
        }
    }

    fn after<T>(&self, done: Done<T>, t: Timing) -> Done<T> {
        pause(t.post);
        done
    }
}
