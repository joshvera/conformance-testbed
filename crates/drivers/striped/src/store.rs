//! A bank store of four accounts behind two lock stripes, used from many threads at once.
//!
//! Account `a` lives in stripe `a % STRIPES`, slot `a / STRIPES`. A stripe's lock covers the
//! balances of both its accounts, the amounts transfers from them have reserved (`held`),
//! the stripe's running `total`, and its operation count. A transfer runs in two phases: it
//! reserves `n` of `from` under `from`'s stripe lock (refusing if the balance less what is
//! already held is short), then takes both stripes' locks in stripe order, checks again,
//! applies, and releases the reservation. Deposits also add to a store-wide ledger of all
//! money deposited, under the ledger's lock, while holding their stripe's lock.
//!
//! Every operation that takes effect takes a ticket from one global counter while it holds
//! what makes it atomic: the true order. Nothing a test checks reads the tickets.
//!
//! `Bug` selects a seeded bug; `Bug::None` is the correct store.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// A balance may not go above this (the spec's `CAP`).
#[cfg(not(feature = "cap8"))]
pub const CAP: i64 = 4;
/// F0006 stage 1b's deeper model (`specs/bank/bank_cap8.spock`).
#[cfg(feature = "cap8")]
pub const CAP: i64 = 8;
pub const ACCOUNTS: usize = 4;
pub const STRIPES: usize = 2;

/// A seeded bug in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bug {
    /// Correct.
    None,
    /// `deposit` reads the balance under the stripe lock, lets go, and writes `read + n`
    /// later: two deposits in flight on one stripe can lose one.
    LostUpdate,
    /// `transfer` skips its reservation and checks `from`'s balance before taking the locks
    /// for the apply, without checking again: two transfers from one account can overdraw.
    Overdraft,
    /// `deposit` copies its stripe's whole `bal` row under the lock, checks the cap on the
    /// copy, lets go, and later writes the whole row back (with its own slot bumped): a
    /// deposit to the other account of the same stripe that lands in between is wiped out.
    StaleRow,
    /// `deposit` takes a fast path that accepts without checking the account when the
    /// stripe's `total` plus `n` is within the cap, but bumps `total` in a second critical
    /// section from a value read in the first: two deposits on one stripe can lose a bump,
    /// and the low `total` then lets a deposit push an account over the cap.
    TotalGuard,
    /// `transfer` releases its reservation after the apply by reading `held` under the
    /// locks and writing `read - n` back in a later critical section: transfers in flight
    /// from one account can lose a reservation or a release, so `held` drifts and later
    /// transfers are refused (or let through phase 1) wrongly.
    HeldLeak,
}

impl Bug {
    pub const ALL: &[Bug] = &[
        Bug::None,
        Bug::LostUpdate,
        Bug::Overdraft,
        Bug::StaleRow,
        Bug::TotalGuard,
        Bug::HeldLeak,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Bug::None => "none",
            Bug::LostUpdate => "lost_update",
            Bug::Overdraft => "overdraft",
            Bug::StaleRow => "stale_row",
            Bug::TotalGuard => "total_guard",
            Bug::HeldLeak => "held_leak",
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
/// takes to return after letting go, and a bug's window between a read and its write.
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

pub fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

#[derive(Debug, Default)]
pub struct Stripe {
    /// Balances of this stripe's accounts, by slot.
    pub bal: Vec<i64>,
    /// Amounts reserved by transfers in flight from each account, by slot.
    pub held: Vec<i64>,
    /// The sum of `bal`.
    pub total: i64,
    /// Operations that took effect on this stripe.
    pub ops: u64,
}

#[derive(Debug, Default)]
pub struct Ledger {
    /// All money ever deposited.
    pub deposited: i64,
}

pub struct Store {
    pub stripes: Vec<Mutex<Stripe>>,
    pub ledger: Mutex<Ledger>,
    pub bug: Bug,
    tickets: AtomicU64,
}

pub fn stripe_of(a: usize) -> usize {
    a % STRIPES
}

pub fn slot_of(a: usize) -> usize {
    a / STRIPES
}

impl Store {
    pub fn new(bug: Bug) -> Store {
        let per = ACCOUNTS / STRIPES;
        Store {
            stripes: (0..STRIPES)
                .map(|_| {
                    Mutex::new(Stripe {
                        bal: vec![0; per],
                        held: vec![0; per],
                        ..Default::default()
                    })
                })
                .collect(),
            ledger: Mutex::new(Ledger::default()),
            bug,
            tickets: AtomicU64::new(1),
        }
    }

    /// How many operations have taken effect.
    pub fn applied(&self) -> u64 {
        self.tickets.load(Ordering::SeqCst) - 1
    }

    fn ticket(&self) -> u64 {
        self.tickets.fetch_add(1, Ordering::SeqCst)
    }

    fn after<T>(&self, done: Done<T>, t: Timing) -> Done<T> {
        pause(t.post);
        done
    }

    /// Adds `n` to account `a`; returns its new balance.
    pub fn deposit(&self, a: usize, n: i64, t: Timing) -> Done<i64> {
        let (s, i) = (stripe_of(a), slot_of(a));
        if self.bug == Bug::LostUpdate {
            let read = self.stripes[s].lock().unwrap().bal[i];
            if read + n > CAP {
                return self.after(Done::Refused("over the cap"), t);
            }
            pause(t.window);
            let mut st = self.stripes[s].lock().unwrap();
            let before = st.bal[i];
            st.bal[i] = read + n;
            st.total += read + n - before;
            st.ops += 1;
            self.ledger.lock().unwrap().deposited += n;
            pause(t.hold);
            let done = Done::Took(read + n, self.ticket());
            drop(st);
            return self.after(done, t);
        }
        if self.bug == Bug::StaleRow {
            let mut row = self.stripes[s].lock().unwrap().bal.clone();
            if row[i] + n > CAP {
                return self.after(Done::Refused("over the cap"), t);
            }
            pause(t.window);
            let mut st = self.stripes[s].lock().unwrap();
            row[i] += n;
            st.bal = row;
            st.total = st.bal.iter().sum();
            st.ops += 1;
            self.ledger.lock().unwrap().deposited += n;
            pause(t.hold);
            let done = Done::Took(st.bal[i], self.ticket());
            drop(st);
            return self.after(done, t);
        }
        if self.bug == Bug::TotalGuard {
            let mut st = self.stripes[s].lock().unwrap();
            // Balances are never negative, so a stripe total within the cap bounds the account.
            let fast = st.total + n <= CAP;
            if !fast && st.bal[i] + n > CAP {
                drop(st);
                return self.after(Done::Refused("over the cap"), t);
            }
            st.bal[i] += n;
            st.ops += 1;
            let tot = st.total;
            self.ledger.lock().unwrap().deposited += n;
            pause(t.hold);
            let done = Done::Took(st.bal[i], self.ticket());
            drop(st);
            pause(t.window);
            self.stripes[s].lock().unwrap().total = tot + n;
            return self.after(done, t);
        }
        let mut st = self.stripes[s].lock().unwrap();
        if st.bal[i] + n > CAP {
            drop(st);
            return self.after(Done::Refused("over the cap"), t);
        }
        st.bal[i] += n;
        st.total += n;
        st.ops += 1;
        self.ledger.lock().unwrap().deposited += n;
        pause(t.hold);
        let done = Done::Took(st.bal[i], self.ticket());
        drop(st);
        self.after(done, t)
    }

    /// Moves `n` from `from` to `to`; returns both new balances.
    pub fn transfer(&self, from: usize, to: usize, n: i64, t: Timing) -> Done<(i64, i64)> {
        if from == to {
            return self.after(Done::Refused("same account"), t);
        }
        let (fs, fi) = (stripe_of(from), slot_of(from));
        let (ts, ti) = (stripe_of(to), slot_of(to));
        let overdraft = self.bug == Bug::Overdraft;
        let leak = self.bug == Bug::HeldLeak;
        let mut held_read = 0;
        // Phase 1: reserve.
        if overdraft {
            let read = self.stripes[fs].lock().unwrap().bal[fi];
            if read < n {
                return self.after(Done::Refused("insufficient"), t);
            }
            pause(t.window);
        } else {
            let mut st = self.stripes[fs].lock().unwrap();
            if st.bal[fi] - st.held[fi] < n {
                drop(st);
                return self.after(Done::Refused("insufficient"), t);
            }
            st.held[fi] += n;
        }
        // Phase 2: apply under both stripes, in stripe order.
        let done = {
            let (lo, hi) = (fs.min(ts), fs.max(ts));
            let mut a = self.stripes[lo].lock().unwrap();
            let mut b = if hi != lo {
                Some(self.stripes[hi].lock().unwrap())
            } else {
                None
            };
            let pick = |s: usize| s == lo;
            macro_rules! st {
                ($s:expr) => {
                    if pick($s) { &mut *a } else { &mut **b.as_mut().unwrap() }
                };
            }
            let short = !overdraft && st!(fs).bal[fi] < n;
            let full = st!(ts).bal[ti] + n > CAP;
            if leak {
                held_read = st!(fs).held[fi];
            } else if !overdraft {
                st!(fs).held[fi] -= n;
            }
            if short || full {
                Done::Refused("insufficient or over the cap")
            } else {
                {
                    let f = st!(fs);
                    f.bal[fi] -= n;
                    f.total -= n;
                    f.ops += 1;
                }
                {
                    let o = st!(ts);
                    o.bal[ti] += n;
                    o.total += n;
                    if ts != fs {
                        o.ops += 1;
                    }
                }
                pause(t.hold);
                let f = st!(fs).bal[fi];
                let o = st!(ts).bal[ti];
                Done::Took((f, o), self.ticket())
            }
        };
        if leak {
            pause(t.window);
            self.stripes[fs].lock().unwrap().held[fi] = held_read - n;
        }
        self.after(done, t)
    }

    /// Reads every balance at once.
    pub fn audit(&self, t: Timing) -> Done<Vec<i64>> {
        let guards: Vec<_> = self.stripes.iter().map(|s| s.lock().unwrap()).collect();
        let all = (0..ACCOUNTS)
            .map(|a| guards[stripe_of(a)].bal[slot_of(a)])
            .collect();
        pause(t.hold);
        let done = Done::Took(all, self.ticket());
        drop(guards);
        self.after(done, t)
    }

    /// Every balance, read under every stripe lock, for `observe`.
    pub fn snapshot(&self) -> Vec<i64> {
        let guards: Vec<_> = self.stripes.iter().map(|s| s.lock().unwrap()).collect();
        (0..ACCOUNTS)
            .map(|a| guards[stripe_of(a)].bal[slot_of(a)])
            .collect()
    }
}
