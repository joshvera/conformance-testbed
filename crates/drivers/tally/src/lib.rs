//! `tally`, the flaky target for shrink calibration (`spock-testgen/flaky-target/DESIGN.md`
//! rev 6, section 4): `specs/tally/tally.spock`'s two counters mod 4 in a store driven by
//! `k = 2` lanes through `harness::lanes`.
//!
//! - [`race`]: free lanes with `bank`'s timing; the bugs fire when the OS overlaps them.
//! - [`dice`]: lock-step rounds serialized by dice, the simulator's semantics, for gate 4.
//!
//! Three switchable bugs, each recorded when it fires in a side channel no verdict reads:
//! `lost_incr` (two `incr(k)` in flight lose one), `torn_move` (a `sum` in flight with a
//! `move` sees it half done), `dropped_write` (an `incr` shows `read + 1` and writes
//! nothing, with probability `eps`: the same-signature noise).

pub mod dice;
pub mod op;
pub mod race;

use std::path::{Path, PathBuf};

use harness::lanes::{self, LaneRun, Mode, Program, Rig, Stepped, Target};
use harness::{DriverError, Input, Rng};
use serde::Serialize;
use serde_json::Value;

use dice::{Dice, DiceRig};
use op::Op;
use race::{Delays, RaceRig};

pub const MODEL: &str = "two_keys";

/// The spec, from this crate's folder.
pub fn spec() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../specs/tally/tally.spock")
        .canonicalize()
        .expect("specs/tally/tally.spock")
}

pub fn target() -> Target {
    Target {
        spock: harness::spock(),
        spec: spec(),
        model: MODEL.into(),
    }
}

/// Which bugs are on in `race` mode.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Bugs {
    pub lost_incr: bool,
    pub torn_move: bool,
    /// `dropped_write`'s probability per `incr`.
    pub eps: f64,
}

impl Bugs {
    pub const NONE: Bugs = Bugs {
        lost_incr: false,
        torn_move: false,
        eps: 0.0,
    };
}

/// A bug that fired: which, and the lane and input index that fired it.
#[derive(Clone, Debug, Serialize)]
pub struct Fired {
    pub bug: &'static str,
    pub lane: usize,
    pub index: usize,
}

/// A run's setup.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case", tag = "mode")]
pub enum Setup {
    Race { bugs: Bugs, delays: Delays },
    Dice { dice: Dice },
}

impl Setup {
    pub fn mode(&self) -> Mode {
        match self {
            Setup::Race { .. } => Mode::Free,
            Setup::Dice { .. } => Mode::Lockstep,
        }
    }

    /// A fresh store for one run of `k` lanes.
    pub fn rig(&self, k: usize) -> TallyRig {
        match *self {
            Setup::Race { bugs, delays } => TallyRig::Race(RaceRig::new(k, bugs, delays)),
            Setup::Dice { dice } => TallyRig::Dice(DiceRig::new(k, dice)),
        }
    }

    /// One run of `program` on a fresh store, its files under `dir`.
    pub fn run(&self, program: &Program, target: &Target, dir: &Path) -> Result<LaneRun, String> {
        let rig = self.rig(program.len());
        let run = lanes::run(&rig, program, self.mode(), target, dir)?;
        std::fs::write(
            dir.join("run.json"),
            serde_json::to_string_pretty(&run.json(program, self.mode())).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        Ok(run)
    }
}

pub enum TallyRig {
    Race(RaceRig),
    Dice(DiceRig),
}

impl Rig for TallyRig {
    fn step(&self, lane: usize, input: &Input) -> Result<Stepped, DriverError> {
        match self {
            TallyRig::Race(r) => r.step(lane, input),
            TallyRig::Dice(r) => r.step(lane, input),
        }
    }

    fn idle(&self, lane: usize) {
        match self {
            TallyRig::Race(r) => r.idle(lane),
            TallyRig::Dice(r) => r.idle(lane),
        }
    }

    fn observe(&self) -> Result<Value, DriverError> {
        match self {
            TallyRig::Race(r) => r.observe(),
            TallyRig::Dice(r) => r.observe(),
        }
    }

    fn record(&self) -> Value {
        match self {
            TallyRig::Race(r) => r.record(),
            TallyRig::Dice(r) => r.record(),
        }
    }
}

/// A walk: `per_lane` inputs drawn uniformly from the seven, for each of `k` lanes.
pub fn walk(rng: &mut Rng, k: usize, per_lane: usize) -> Program {
    let all = Op::all();
    (0..k)
        .map(|_| {
            (0..per_lane)
                .map(|_| all[rng.below(all.len() as u64) as usize].input())
                .collect()
        })
        .collect()
}

/// Whether a run's side channel records a firing of `bug`.
pub fn fired(run: &LaneRun, bug: &str) -> bool {
    run.record["fired"]
        .as_array()
        .is_some_and(|f| f.iter().any(|x| x["bug"] == bug))
}

/// `n` jobs on `workers` threads, each with its own scratch folder under `scratch`; results
/// in job order.
pub fn parallel<T: Send>(
    n: usize,
    workers: usize,
    scratch: &Path,
    job: impl Fn(usize, &Path) -> T + Sync,
) -> Vec<T> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: std::sync::Mutex<Vec<Option<T>>> =
        std::sync::Mutex::new((0..n).map(|_| None).collect());
    std::thread::scope(|s| {
        for w in 0..workers {
            let (next, out, job) = (&next, &out, &job);
            let dir = scratch.join(format!("w{w}"));
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if i >= n {
                        break;
                    }
                    let r = job(i, &dir);
                    out.lock().unwrap()[i] = Some(r);
                }
            });
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(Option::unwrap)
        .collect()
}

/// A run's signature action (`pass` when it matched).
pub fn action(run: &LaneRun) -> String {
    run.failure
        .as_ref()
        .map_or("pass".into(), |f| f.signature.action.clone())
}

/// The signature the eval shrinks toward: a divergence whose blocked heads are all `incr`.
pub fn target_failure(run: &LaneRun) -> bool {
    run.failure.as_ref().is_some_and(|f| {
        f.signature.kind == harness::Kind::Diverged && f.signature.action == "incr"
    })
}

/// Step 5a's `race` setup: every bug on, `dropped_write` at `eps`, `bank`'s delays, untuned.
pub fn race(eps: f64) -> Setup {
    Setup::Race {
        bugs: Bugs {
            lost_incr: true,
            torn_move: true,
            eps,
        },
        delays: Delays::BANK,
    }
}

/// Walks in the eval: 15 inputs per lane, `k = 2`, from a walk seed.
pub fn eval_walk(seed: u64) -> Program {
    walk(&mut Rng::new(seed), 2, 15)
}
