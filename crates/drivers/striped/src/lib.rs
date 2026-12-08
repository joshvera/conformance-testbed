//! F0006 stage 1: a striped four-account bank store, driven two ways.
//!
//! - `walks`: F0004 as specified. `k` lanes give seeded random walks with the driver's
//!   vector clocks, then one stutter-only barrier, then every input of the model once, alone,
//!   in a seeded order (barrier probes), judged by `spock trace --strict` under `--log`.
//! - `stress`: the baseline. The same kind of walk on `k` threads, with the same number of
//!   driver calls, and the store's invariant assertions (`check.rs`) after every operation.
//!
//! `generated.rs` is `spock types specs/bank/bank.spock --model four_accounts --lang rust
//! --lanes`, from spock's F0004 prototype branch (`claude/rfd0019-prototype`).

pub mod check;
pub mod generated;
pub mod store;

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use generated::{
    Account, Action, Applied, Driver, DriverError, Lanes, Observation, Shown, State, Stepped,
    dispatch, dispatch_lanes,
};
use serde_json::{Value, json};
use store::{Bug, Done, Store, Timing};

const ACCOUNTS: [Account; 4] = [Account::A, Account::B, Account::C, Account::D];

fn index(a: &Account) -> usize {
    match a {
        Account::A => 0,
        Account::B => 1,
        Account::C => 2,
        Account::D => 3,
    }
}

thread_local! {
    static TIMING: std::cell::Cell<Timing> = const { std::cell::Cell::new(Timing::NONE) };
}

/// The rig: `Lanes` for walk inputs, `Driver` for the barrier's `observe` and the probes.
pub struct Rig {
    pub store: Store,
}

impl Rig {
    pub fn new(bug: Bug) -> Rig {
        Rig {
            store: Store::new(bug),
        }
    }

    fn timing() -> Timing {
        TIMING.with(|t| t.get())
    }

    fn took<T>(done: Done<T>, show: impl FnOnce(T) -> Shown) -> Stepped {
        match done {
            Done::Took(v, _) => Stepped::Took(show(v)),
            Done::Refused(why) => Stepped::Refused(why.to_string()),
        }
    }

    fn bal(values: Vec<i64>) -> generated::Map<Account, i64> {
        generated::Map(ACCOUNTS.iter().cloned().zip(values).collect())
    }
}

impl Lanes for Rig {
    fn deposit(&self, a: Account, n: i64) -> Result<Stepped, DriverError> {
        let done = self.store.deposit(index(&a), n, Self::timing());
        Ok(Self::took(done, |v| Shown::default().bal_at(&a, &v)))
    }

    fn transfer(&self, from: Account, to: Account, n: i64) -> Result<Stepped, DriverError> {
        let done = self
            .store
            .transfer(index(&from), index(&to), n, Self::timing());
        Ok(Self::took(done, |(f, o)| {
            Shown::default().bal_at(&from, &f).bal_at(&to, &o)
        }))
    }

    fn audit(&self) -> Result<Stepped, DriverError> {
        let done = self.store.audit(Self::timing());
        Ok(Self::took(done, |all| {
            Shown::default().bal(&Self::bal(all))
        }))
    }
}

fn applied(stepped: Stepped) -> Applied {
    match stepped {
        Stepped::Took(_) => Applied::Took,
        Stepped::Refused(why) => Applied::Refused(why),
        Stepped::Unsupported(why) => Applied::Unsupported(why),
    }
}

impl Driver for Rig {
    fn init(state: &State) -> Result<Self, DriverError> {
        if state.bal.0.values().any(|b| *b != 0) {
            return Err("the store starts with every balance 0".into());
        }
        Ok(Rig::new(Bug::None))
    }

    fn deposit(&mut self, a: Account, n: i64) -> Result<Applied, DriverError> {
        Lanes::deposit(self, a, n).map(applied)
    }

    fn transfer(&mut self, from: Account, to: Account, n: i64) -> Result<Applied, DriverError> {
        Lanes::transfer(self, from, to, n).map(applied)
    }

    fn audit(&mut self) -> Result<Applied, DriverError> {
        Lanes::audit(self).map(applied)
    }

    fn observe(&self) -> Result<Observation, DriverError> {
        Ok(Observation {
            bal: Some(Self::bal(self.store.snapshot())),
        })
    }
}

pub use harness::Rng;

/// Seeded walks: `total` inputs drawn uniformly from `Action::all()`, split evenly over `k`
/// lanes. Lane `l`'s draws depend only on the seed and `l`.
pub fn walks(seed: u64, k: usize, total: usize) -> Vec<Vec<Action>> {
    let all = Action::all();
    (0..k)
        .map(|l| {
            let mut rng = Rng::new(seed * 1000 + l as u64 + 1);
            (0..total / k)
                .map(|_| all[rng.below(all.len() as u64) as usize].clone())
                .collect()
        })
        .collect()
}

/// Operation delays: each operation holds its locks 0..=`hold_us` µs, returns 0..=`post_us`
/// µs after letting go, and a bug's window is `window_us`.
#[derive(Clone, Copy, Debug)]
pub struct Delays {
    pub hold_us: u64,
    pub post_us: u64,
    pub window_us: u64,
}

fn timing(rng: &mut Rng, d: Delays) -> Timing {
    Timing {
        hold: Duration::from_micros(rng.below(d.hold_us + 1)),
        post: Duration::from_micros(rng.below(d.post_us + 1)),
        window: Duration::from_micros(d.window_us),
    }
}

fn lane_name(l: usize) -> String {
    format!("l{}", l + 1)
}

/// The result of one arm's run.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// Whether the run caught the bug: `spock trace` exit 14, or a failed assertion.
    pub caught: bool,
    /// What caught it: `refused_enabled`, `mismatch_lane`, `mismatch_barrier`,
    /// `mismatch_probe`, or an assertion's message.
    pub how: String,
    /// Driver calls the run made.
    pub calls: usize,
}

/// F0004's run: walks in lanes, the barrier, probes; logs under `dir`, checked by `spock`.
pub fn run_walks(
    spock: &Path,
    spec: &Path,
    model: &str,
    dir: &Path,
    bug: Bug,
    seed: u64,
    lanes: &[Vec<Action>],
    delays: Delays,
) -> Result<Outcome, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let k = lanes.len();
    let mut rig = Rig::new(bug);
    let counts = Mutex::new(vec![0u64; k]);
    let init = rig.observe().map_err(|e| e.to_string())?;
    let logs: Vec<Vec<String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = lanes
            .iter()
            .enumerate()
            .map(|(l, walk)| {
                let (rig, counts) = (&rig, &counts);
                scope.spawn(move || {
                    let mut rng = Rng::new(seed * 7_000_003 + l as u64 + 17);
                    let mut lines = vec![json!({"state": {}}).to_string()];
                    for action in walk {
                        TIMING.with(|t| t.set(timing(&mut rng, delays)));
                        let mut clock = counts.lock().unwrap().clone();
                        let stepped = dispatch_lanes(rig, action).expect("no driver error");
                        let own = {
                            let mut c = counts.lock().unwrap();
                            c[l] += 1;
                            c[l]
                        };
                        clock[l] = own;
                        if let Stepped::Took(shown) = stepped {
                            let clk: serde_json::Map<String, Value> = clock
                                .iter()
                                .enumerate()
                                .filter(|(o, c)| *o == l || **c > 0)
                                .map(|(o, c)| (lane_name(o), json!(c)))
                                .collect();
                            lines.push(
                                json!({"action": action.name(), "args": action.args(),
                                    "state": shown.0, "clock": clk})
                                .to_string(),
                            );
                        }
                    }
                    lines
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut calls: usize = lanes.iter().map(Vec::len).sum();

    // The barrier, then every input once in a seeded order.
    let finals = counts.lock().unwrap().clone();
    let mut last = vec![json!({"state": init}).to_string()];
    let clk: serde_json::Map<String, Value> = finals
        .iter()
        .enumerate()
        .map(|(l, c)| (lane_name(l), json!(c)))
        .collect();
    last.push(
        json!({"stutter": true, "state": rig.observe().map_err(|e| e.to_string())?, "clock": clk})
            .to_string(),
    );
    let mut all = Action::all();
    Rng::new(seed * 7919 + 13).shuffle(&mut all);
    let mut refused = 0;
    for action in all {
        calls += 1;
        let (name, args) = (action.name(), action.args());
        match dispatch(&mut rig, &action).expect("no driver error") {
            Applied::Took => {
                let obs = rig.observe().map_err(|e| e.to_string())?;
                last.push(json!({"action": name, "args": args, "state": obs}).to_string());
            }
            Applied::Refused(_) => {
                refused += 1;
                last.push(json!({"refused": true, "action": name, "args": args}).to_string());
                let obs = rig.observe().map_err(|e| e.to_string())?;
                last.push(json!({"stutter": true, "state": obs}).to_string());
            }
            Applied::Unsupported(_) => {}
        }
    }

    let mut args: Vec<String> = vec![
        "trace".into(),
        spec.display().to_string(),
        "--model".into(),
        model.into(),
    ];
    for (l, lines) in logs.iter().enumerate() {
        let path = dir.join(format!("{}.jsonl", lane_name(l)));
        std::fs::write(&path, lines.join("\n") + "\n").map_err(|e| e.to_string())?;
        args.extend([
            "--log".into(),
            format!("{}={}", lane_name(l), path.display()),
        ]);
    }
    let path = dir.join("last.jsonl");
    std::fs::write(&path, last.join("\n") + "\n").map_err(|e| e.to_string())?;
    args.extend(["--log".into(), format!("last={}", path.display())]);
    args.extend([
        "--strict".into(),
        "--max-inconclusive".into(),
        refused.to_string(),
        "--json".into(),
    ]);
    let out = Command::new(spock)
        .args(&args)
        .output()
        .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("trace.json"), &out.stdout).map_err(|e| e.to_string())?;
    let exit = out.status.code().unwrap_or(-1);
    if exit != 0 && exit != 14 {
        return Err(format!(
            "spock trace exit {exit}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let how = if exit == 14 {
        let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        let o = &report["outcome"];
        if o["refused"]["verdict"] == "failed" {
            "refused_enabled".into()
        } else if o["log"] == "last" {
            if o["line"].as_u64().unwrap_or(0) <= 2 {
                "mismatch_barrier".into()
            } else {
                "mismatch_probe".into()
            }
        } else {
            "mismatch_lane".into()
        }
    } else {
        String::new()
    };
    Ok(Outcome {
        caught: exit == 14,
        how,
        calls,
    })
}

/// The baseline: the walks on `k` threads with the store's assertions after every
/// operation, and once more with nothing in flight.
pub fn run_stress(bug: Bug, seed: u64, lanes: &[Vec<Action>], delays: Delays) -> Outcome {
    let rig = Rig::new(bug);
    let failed: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for (l, walk) in lanes.iter().enumerate() {
            let (rig, failed) = (&rig, &failed);
            scope.spawn(move || {
                let mut rng = Rng::new(seed * 7_000_003 + l as u64 + 17);
                for action in walk {
                    TIMING.with(|t| t.set(timing(&mut rng, delays)));
                    dispatch_lanes(rig, action).expect("no driver error");
                    if let Err(e) = check::check(&rig.store, false) {
                        failed.lock().unwrap().get_or_insert(e);
                    }
                }
            });
        }
    });
    if let Err(e) = check::check(&rig.store, true) {
        failed.lock().unwrap().get_or_insert(e);
    }
    let how = failed.into_inner().unwrap().unwrap_or_default();
    Outcome {
        caught: !how.is_empty(),
        how,
        calls: lanes.iter().map(Vec::len).sum(),
    }
}

/// The accounts an input names; `audit` reads them all.
pub fn keys(action: &Action) -> Vec<usize> {
    match action {
        Action::Deposit { a, .. } => vec![index(a)],
        Action::Transfer { from, to, .. } => vec![index(from), index(to)],
        Action::Audit => (0..ACCOUNTS.len()).collect(),
    }
}

/// The same input with its accounts renamed by `perm` (account `i` becomes `perm[i]`).
pub fn rename(action: &Action, perm: &[usize]) -> Action {
    let r = |a: &Account| ACCOUNTS[perm[index(a)]].clone();
    match action {
        Action::Deposit { a, n } => Action::Deposit { a: r(a), n: *n },
        Action::Transfer { from, to, n } => Action::Transfer {
            from: r(from),
            to: r(to),
            n: *n,
        },
        Action::Audit => Action::Audit,
    }
}

/// A guard case: its prefix and its last input with what the model expects of it.
#[derive(Clone, Debug)]
pub struct GuardCase {
    pub id: String,
    pub prefix: Vec<Action>,
    pub last: Action,
    pub expect: String,
}

impl GuardCase {
    pub fn keys(&self) -> Vec<usize> {
        let mut k: Vec<usize> = self
            .prefix
            .iter()
            .chain([&self.last])
            .flat_map(keys)
            .collect();
        k.sort();
        k.dedup();
        k
    }
}

/// One run of stage 1b: lanes of inputs (case prefixes or walk inputs), then the barrier,
/// the case's last inputs alone (refused first), then up to `probes` barrier probes.
/// Records the trace verdict and the store's assertions separately.
#[derive(Clone, Debug, Default)]
pub struct Mixed {
    /// `spock trace` exit 14, and what failed.
    pub trace_caught: bool,
    pub how: String,
    /// The first failed assertion, if any (after every lane step, with nothing in flight
    /// after the lanes, and after the probes).
    pub assertion: Option<String>,
    /// Cases whose last input didn't get its expected outcome (only when the trace passed).
    pub missed: Vec<String>,
    /// Lane inputs the store refused at the cap (`over the cap`).
    pub cap_refusals: usize,
    pub concurrent: usize,
    pub sequential: usize,
}

#[allow(clippy::too_many_arguments)]
pub fn run_mixed(
    spock: &Path,
    spec: &Path,
    model: &str,
    dir: &Path,
    bug: Bug,
    seed: u64,
    lanes: &[Vec<Action>],
    lasts: &[GuardCase],
    probes: usize,
    delays: Delays,
) -> Result<Mixed, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let k = lanes.len();
    let mut rig = Rig::new(bug);
    let counts = Mutex::new(vec![0u64; k]);
    let failed: Mutex<Option<String>> = Mutex::new(None);
    let cap_refusals = std::sync::atomic::AtomicUsize::new(0);
    let init = rig.observe().map_err(|e| e.to_string())?;
    let logs: Vec<Vec<String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = lanes
            .iter()
            .enumerate()
            .map(|(l, walk)| {
                let (rig, counts, failed, cap_refusals) = (&rig, &counts, &failed, &cap_refusals);
                scope.spawn(move || {
                    let mut rng = Rng::new(seed * 7_000_003 + l as u64 + 17);
                    let mut lines = vec![json!({"state": {}}).to_string()];
                    for action in walk {
                        TIMING.with(|t| t.set(timing(&mut rng, delays)));
                        let mut clock = counts.lock().unwrap().clone();
                        let stepped = dispatch_lanes(rig, action).expect("no driver error");
                        let own = {
                            let mut c = counts.lock().unwrap();
                            c[l] += 1;
                            c[l]
                        };
                        clock[l] = own;
                        if let Err(e) = check::check(&rig.store, false) {
                            failed.lock().unwrap().get_or_insert(e);
                        }
                        match stepped {
                            Stepped::Took(shown) => {
                                let clk: serde_json::Map<String, Value> = clock
                                    .iter()
                                    .enumerate()
                                    .filter(|(o, c)| *o == l || **c > 0)
                                    .map(|(o, c)| (lane_name(o), json!(c)))
                                    .collect();
                                lines.push(
                                    json!({"action": action.name(), "args": action.args(),
                                        "state": shown.0, "clock": clk})
                                    .to_string(),
                                );
                            }
                            Stepped::Refused(why) if why == "over the cap" => {
                                cap_refusals.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            }
                            _ => {}
                        }
                    }
                    lines
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    if let Err(e) = check::check(&rig.store, true) {
        failed.lock().unwrap().get_or_insert(e);
    }
    let concurrent: usize = lanes.iter().map(Vec::len).sum();
    let mut sequential = 0;

    let finals = counts.lock().unwrap().clone();
    let mut last = vec![json!({"state": init}).to_string()];
    let clk: serde_json::Map<String, Value> = finals
        .iter()
        .enumerate()
        .map(|(l, c)| (lane_name(l), json!(c)))
        .collect();
    last.push(
        json!({"stutter": true, "state": rig.observe().map_err(|e| e.to_string())?, "clock": clk})
            .to_string(),
    );
    let mut refused = 0;
    // What each last input did: (case, expect, took, line of its refused line).
    let mut outcomes: Vec<(String, String, bool, usize)> = Vec::new();
    let mut give =
        |rig: &mut Rig, last: &mut Vec<String>, action: &Action| -> Result<(bool, usize), String> {
            let (name, args) = (action.name(), action.args());
            match dispatch(rig, action).expect("no driver error") {
                Applied::Took => {
                    let obs = rig.observe().map_err(|e| e.to_string())?;
                    last.push(json!({"action": name, "args": args, "state": obs}).to_string());
                    Ok((true, 0))
                }
                Applied::Refused(_) => {
                    refused += 1;
                    last.push(json!({"refused": true, "action": name, "args": args}).to_string());
                    let at = last.len();
                    let obs = rig.observe().map_err(|e| e.to_string())?;
                    last.push(json!({"stutter": true, "state": obs}).to_string());
                    Ok((false, at))
                }
                Applied::Unsupported(_) => Ok((false, 0)),
            }
        };
    let mut order: Vec<&GuardCase> = lasts.iter().collect();
    order.sort_by_key(|c| (c.expect != "refused", c.id.clone()));
    for case in order {
        sequential += 1;
        let (took, line) = give(&mut rig, &mut last, &case.last)?;
        outcomes.push((case.id.clone(), case.expect.clone(), took, line));
    }
    let mut all = Action::all();
    Rng::new(seed * 7919 + 13).shuffle(&mut all);
    for action in all.into_iter().take(probes) {
        sequential += 1;
        give(&mut rig, &mut last, &action)?;
    }
    if let Err(e) = check::check(&rig.store, true) {
        failed.lock().unwrap().get_or_insert(e);
    }

    let mut args: Vec<String> = vec![
        "trace".into(),
        spec.display().to_string(),
        "--model".into(),
        model.into(),
    ];
    for (l, lines) in logs.iter().enumerate() {
        let path = dir.join(format!("{}.jsonl", lane_name(l)));
        std::fs::write(&path, lines.join("\n") + "\n").map_err(|e| e.to_string())?;
        args.extend([
            "--log".into(),
            format!("{}={}", lane_name(l), path.display()),
        ]);
    }
    let path = dir.join("last.jsonl");
    std::fs::write(&path, last.join("\n") + "\n").map_err(|e| e.to_string())?;
    args.extend(["--log".into(), format!("last={}", path.display())]);
    args.extend([
        "--strict".into(),
        "--max-inconclusive".into(),
        refused.to_string(),
        "--json".into(),
    ]);
    let out = Command::new(spock)
        .args(&args)
        .output()
        .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("trace.json"), &out.stdout).map_err(|e| e.to_string())?;
    let exit = out.status.code().unwrap_or(-1);
    if exit != 0 && exit != 14 {
        return Err(format!(
            "spock trace exit {exit}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let how = if exit == 14 {
        let o = &report["outcome"];
        if o["refused"]["verdict"] == "failed" {
            "refused_enabled".to_string()
        } else if o["log"] == "last" {
            if o["line"].as_u64().unwrap_or(0) <= 2 {
                "mismatch_barrier".into()
            } else {
                "mismatch_after_barrier".into()
            }
        } else {
            "mismatch_lane".into()
        }
    } else {
        String::new()
    };
    let mut missed = Vec::new();
    if exit == 0 {
        let verdicts: std::collections::BTreeMap<u64, String> = report["strict"]["probes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["log"] == "last")
            .map(|p| {
                (
                    p["line"].as_u64().unwrap(),
                    p["verdict"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        for (case, expect, took, line) in outcomes {
            let ok = match (expect.as_str(), took) {
                ("refused", false) => verdicts.get(&(line as u64)).is_some_and(|v| v == "passed"),
                ("refused", true) => false,
                (_, took) => took,
            };
            if !ok {
                missed.push(case);
            }
        }
    }
    Ok(Mixed {
        trace_caught: exit == 14,
        how,
        assertion: failed.into_inner().unwrap(),
        missed,
        cap_refusals: cap_refusals.into_inner(),
        concurrent,
        sequential,
    })
}
