//! `race` mode (DESIGN.md section 4.3): a lock per key, as `bank`'s store, with free lanes and
//! `bank`'s delays drawn afresh per run. `lost_incr` and `torn_move` fire only when the OS
//! overlaps their windows; `dropped_write` fires with probability `eps` per `incr`, from
//! fresh entropy. Every firing is written to a side channel no verdict reads.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use harness::lanes::{Rig, Stepped};
use harness::{DriverError, Input, Rng};
use serde::Serialize;
use serde_json::{Value, json};

use crate::op::{M, Op, shown_all, shown_incr, shown_move};
use crate::{Bugs, Fired};

/// The most an operation holds its locks and takes to return, and each key's bug window.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Delays {
    pub hold_us: u64,
    pub post_us: u64,
    /// `lost_incr`'s window between read and write, per key; `torn_move`'s window between
    /// debit and credit is its `from` key's.
    pub window_us: [u64; 2],
}

impl Delays {
    /// `bank`'s: hold and return up to 300 µs, a 300 µs window.
    pub const BANK: Delays = Delays {
        hold_us: 300,
        post_us: 300,
        window_us: [300, 300],
    };
}

fn pause(us: u64) {
    if us > 0 {
        std::thread::sleep(Duration::from_micros(us));
    }
}

pub struct RaceRig {
    v: [Mutex<i64>; 2],
    bugs: Bugs,
    delays: Delays,
    /// Moves between their debit and their credit (`torn_move`).
    torn: AtomicU64,
    /// Each lane's delay draws.
    rngs: Vec<Mutex<Rng>>,
    /// Each lane's inputs so far, to name a firing's input.
    at: Vec<AtomicU64>,
    fired: Mutex<Vec<Fired>>,
}

impl RaceRig {
    pub fn new(k: usize, bugs: Bugs, delays: Delays) -> RaceRig {
        RaceRig {
            v: [Mutex::new(0), Mutex::new(0)],
            bugs,
            delays,
            torn: AtomicU64::new(0),
            rngs: (0..k).map(|_| Mutex::new(Rng::fresh())).collect(),
            at: (0..k).map(|_| AtomicU64::new(0)).collect(),
            fired: Mutex::new(Vec::new()),
        }
    }

    fn fire(&self, bug: &'static str, lane: usize, index: u64) {
        self.fired.lock().unwrap().push(Fired {
            bug,
            lane,
            index: index as usize,
        });
    }

    fn incr(&self, lane: usize, index: u64, k: usize, hold: u64) -> Value {
        let drop = self.bugs.eps > 0.0 && self.rngs[lane].lock().unwrap().unit() < self.bugs.eps;
        if drop {
            let read = *self.v[k].lock().unwrap();
            self.fire("dropped_write", lane, index);
            pause(hold);
            return shown_incr(k, (read + 1) % M);
        }
        if self.bugs.lost_incr {
            let read = *self.v[k].lock().unwrap();
            pause(self.delays.window_us[k]);
            let mut v = self.v[k].lock().unwrap();
            if *v != read {
                self.fire("lost_incr", lane, index);
            }
            *v = (read + 1) % M;
            pause(hold);
            return shown_incr(k, *v);
        }
        let mut v = self.v[k].lock().unwrap();
        *v = (*v + 1) % M;
        pause(hold);
        shown_incr(k, *v)
    }

    fn mv(&self, from: usize, to: usize, hold: u64) -> Value {
        if self.bugs.torn_move {
            let f = {
                let mut f = self.v[from].lock().unwrap();
                *f = (*f + M - 1) % M;
                self.torn.fetch_add(1, Ordering::SeqCst);
                *f
            };
            pause(self.delays.window_us[from]);
            let mut t = self.v[to].lock().unwrap();
            *t = (*t + 1) % M;
            self.torn.fetch_sub(1, Ordering::SeqCst);
            pause(hold);
            return shown_move(from, to, f, *t);
        }
        // Both locks, in key order.
        let (a, b) = (from.min(to), from.max(to));
        let mut ga = self.v[a].lock().unwrap();
        let mut gb = self.v[b].lock().unwrap();
        let (f, t) = if from < to {
            (&mut *ga, &mut *gb)
        } else {
            (&mut *gb, &mut *ga)
        };
        *f = (*f + M - 1) % M;
        *t = (*t + 1) % M;
        pause(hold);
        shown_move(from, to, *f, *t)
    }

    fn sum(&self, lane: usize, index: u64, hold: u64) -> Value {
        let a = self.v[0].lock().unwrap();
        let b = self.v[1].lock().unwrap();
        if self.torn.load(Ordering::SeqCst) > 0 {
            self.fire("torn_move", lane, index);
        }
        pause(hold);
        shown_all([*a, *b])
    }
}

impl Rig for RaceRig {
    fn step(&self, lane: usize, input: &Input) -> Result<Stepped, DriverError> {
        let op = Op::of(input)?;
        let index = self.at[lane].fetch_add(1, Ordering::SeqCst);
        if op.refused() {
            return Ok(Stepped::Refused("same key".into()));
        }
        let (hold, post) = {
            let mut r = self.rngs[lane].lock().unwrap();
            (
                r.below(self.delays.hold_us + 1),
                r.below(self.delays.post_us + 1),
            )
        };
        let shown = match op {
            Op::Incr(k) => self.incr(lane, index, k, hold),
            Op::Move(a, b) => self.mv(a, b, hold),
            Op::Sum => self.sum(lane, index, hold),
        };
        pause(post);
        Ok(Stepped::Took(shown))
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let a = *self.v[0].lock().unwrap();
        let b = *self.v[1].lock().unwrap();
        Ok(json!({"v": [["A", a], ["B", b]]}))
    }

    fn record(&self) -> Value {
        json!({"fired": *self.fired.lock().unwrap()})
    }
}
