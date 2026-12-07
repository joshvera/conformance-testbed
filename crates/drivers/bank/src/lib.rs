//! `generated.rs` is `spock types specs/bank/bank.spock --model two_accounts --lang rust
//! --lanes`, from F0004's prototype branch of spock (`claude/rfd0019-prototype`).
//!
//! F0004's edge-soundness experiment: a threaded bank store driven by `k` lanes, each lane
//! writing a Slice 3 log with the driver's vector clock, one stutter-only barrier, and each
//! case's last input given alone after it. The store's tickets (its true order) check every
//! edge a lane's clock claims; `spock trace` gives the verdict.

pub mod generated;
pub mod store;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use generated::{
    Account, Action, Applied, Driver, DriverError, Lanes, Observation, Shown, State, Stepped,
    dispatch, dispatch_lanes,
};
use serde_json::{Value, json};
use store::{Bug, Done, Store, Timing};

fn index(a: &Account) -> usize {
    match a {
        Account::A => 0,
        Account::B => 1,
    }
}

const ACCOUNTS: [Account; 2] = [Account::A, Account::B];

thread_local! {
    /// The calling lane's delays for its next operation.
    static TIMING: Cell<Timing> = const { Cell::new(Timing::NONE) };
    /// The ticket of the calling thread's last operation that took effect: the experiment's
    /// side channel to the true order, which no log or verdict reads.
    static TICKET: Cell<u64> = const { Cell::new(0) };
}

/// The rig: `Lanes` for the prefix inputs, `Driver` for `init`, the barrier's `observe`,
/// and the last inputs (F0004, The `Lanes` trait).
pub struct Rig {
    store: Arc<Store>,
}

impl Rig {
    pub fn new(bug: Bug) -> Rig {
        Rig {
            store: Arc::new(Store::new(ACCOUNTS.len(), bug)),
        }
    }

    fn timing() -> Timing {
        TIMING.with(|t| t.get())
    }

    fn took<T>(done: Done<T>, show: impl FnOnce(T) -> Shown) -> Stepped {
        match done {
            Done::Took(v, ticket) => {
                TICKET.with(|t| t.set(ticket));
                Stepped::Took(show(v))
            }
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

/// A seeded bug in the driver itself (F0004, Which errors are safe).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DriverBug {
    None,
    /// The clock is read after the step returns, not before it is issued.
    LateClock,
    /// The lane's own count goes up before the step returns (as a driver that returns
    /// `Took` before the system applies would).
    EarlyCount,
    /// Deposits go to an applier thread that applies them 2 ms later, and the step returns
    /// `Took` (showing nothing) as soon as the deposit is handed over: a system that
    /// acknowledges before applying, driven as if the ack meant applied.
    AckBeforeApply,
    /// The same applier thread, with the step waiting until the deposit is applied: the
    /// contract kept for that system (the control for `AckBeforeApply`).
    ApplierWaits,
}

/// How long the applier thread waits before applying a deposit.
const APPLIER_DELAY: Duration = Duration::from_millis(2);

/// What a lane's hold may wait on, shared with an applier thread.
type Counts = Arc<Mutex<Vec<u64>>>;

impl DriverBug {
    pub fn name(self) -> &'static str {
        match self {
            DriverBug::None => "none",
            DriverBug::LateClock => "late_clock",
            DriverBug::EarlyCount => "early_count",
            DriverBug::AckBeforeApply => "ack_before_apply",
            DriverBug::ApplierWaits => "applier_waits",
        }
    }
}

/// One input of a case, as a case file gives it.
#[derive(Clone, Debug)]
pub struct Input {
    pub action: Action,
    /// `taken`, `refused` or `either`.
    pub expect: String,
}

#[derive(Clone, Debug)]
pub struct Case {
    pub id: String,
    pub inputs: Vec<Input>,
    /// Whether the last input is given after the barrier. A workload of random inputs has
    /// no last input: every input is a lane's.
    pub has_last: bool,
    /// A held schedule: what the lane waits for before the case's first input, and its
    /// delays for this case's inputs instead of random ones.
    pub hold: Option<Held>,
}

/// A held schedule (F0004, Which errors are safe: "hold one input at a point inside the
/// system until the other returns"). Each hold waits for its condition, or gives up after
/// `HOLD_LIMIT`: a correct driver can never make some of them true, and must not deadlock.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    /// Before the case's first input.
    pub wait: Wait,
    /// Whether a correct driver can never meet `wait`, so it gives up at `HOLD_LIMIT`
    /// without counting as unmet.
    pub may_time_out: bool,
    /// Between the driver's count or ack and the store getting the input.
    pub pre: Wait,
    /// Between the store finishing the input and the step returning.
    pub post: Wait,
}

#[derive(Clone, Copy, Debug)]
pub enum Wait {
    None,
    /// Until lane `.0`'s return count is at least `.1`.
    Count(usize, u64),
    /// Until at least this many operations have taken effect in the store.
    Applied(u64),
}

/// The longest a hold waits.
pub const HOLD_LIMIT: Duration = Duration::from_millis(20);

/// The longest a hold that a correct driver can always meet waits: five times
/// `HOLD_LIMIT`, so it outlasts any hold that times out by design before it.
pub const REQUIRED_LIMIT: Duration = Duration::from_millis(100);

/// Holds in this run that a correct driver can meet and that gave up (runs go one at a
/// time): a held run with any is an error, not a pass.
static UNMET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Waits until `w` holds, up to `REQUIRED_LIMIT`, counting a hold that gave up in `UNMET`.
fn hold(w: Wait, counts: &Mutex<Vec<u64>>, store: &Store) {
    if !wait_for(w, counts, store, REQUIRED_LIMIT) {
        UNMET.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Waits until `w` holds or `limit` passes; whether it held.
fn wait_for(w: Wait, counts: &Mutex<Vec<u64>>, store: &Store, limit: Duration) -> bool {
    let start = Instant::now();
    loop {
        let ready = match w {
            Wait::None => true,
            Wait::Count(lane, n) => counts.lock().unwrap()[lane] >= n,
            Wait::Applied(n) => store.applied() >= n,
        };
        if ready {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_micros(20));
    }
}

/// The held-overlap workloads, two lanes: lane 1 deposits 2 into A, lane 2 audits.
/// `held_return`: lane 2 audits once lane 1's count says it returned, and lane 1's deposit
/// reaches the store only after lane 2's audit took effect. `held_apply`: lane 2 audits once the
/// deposit took effect, and lane 1 returns only after lane 2 returned. A driver that keeps
/// the rules passes both (each hold it can't satisfy times out); `early_count` and
/// `ack_before_apply` make a wrong edge in the first, `late_clock` in the second, and the
/// audit's balances contradict it.
pub fn held(kind: &str) -> Vec<Vec<Case>> {
    let lane2_returned = Wait::Count(1, 1);
    // Lane 2's audit took effect: not its count, which `early_count` raises before the
    // audit runs.
    let lane2_applied = Wait::Applied(1);
    let (first, second) = if kind == "held_return" {
        (
            Held {
                wait: Wait::None,
                may_time_out: false,
                pre: lane2_applied,
                post: Wait::None,
            },
            Held {
                wait: Wait::Count(0, 1),
                may_time_out: true,
                pre: Wait::None,
                post: Wait::None,
            },
        )
    } else {
        (
            Held {
                wait: Wait::None,
                may_time_out: false,
                pre: Wait::None,
                post: lane2_returned,
            },
            Held {
                wait: Wait::Applied(1),
                may_time_out: false,
                pre: Wait::None,
                post: Wait::None,
            },
        )
    };
    let case = |id: &str, action: Action, hold: Held| Case {
        id: id.into(),
        inputs: vec![Input {
            action,
            expect: "taken".into(),
        }],
        has_last: false,
        hold: Some(hold),
    };
    vec![
        vec![case(
            "deposit",
            Action::Deposit {
                a: Account::A,
                n: 2,
            },
            first,
        )],
        vec![case("audit", Action::Audit, second)],
    ]
}

impl Case {
    fn prefix(&self) -> &[Input] {
        if self.has_last {
            &self.inputs[..self.inputs.len() - 1]
        } else {
            &self.inputs
        }
    }
}

/// Reads a directory of RFD0016 case files (all but `goals.json`), by case id.
pub fn read_cases(dir: &Path) -> Result<Vec<Case>, String> {
    let mut out = Vec::new();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && !p.ends_with("goals.json"))
        .collect();
    paths.sort();
    for path in paths {
        let case: Value = serde_json::from_slice(&std::fs::read(&path).unwrap())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let inputs = case["inputs"]
            .as_array()
            .ok_or("no inputs")?
            .iter()
            .map(|i| {
                Ok(Input {
                    action: Action::from_step(i["action"].as_str().unwrap_or(""), &i["args"])?,
                    expect: i["expect"].as_str().unwrap_or("taken").to_string(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        out.push(Case {
            id: case["goal"].as_str().unwrap_or("").to_string(),
            inputs,
            has_last: true,
            hold: None,
        });
    }
    Ok(out)
}

pub use harness::Rng;

/// `m` random inputs per case, one case per lane: the stress workload.
pub fn random_cases(lanes: usize, m: usize, rng: &mut Rng) -> Vec<Case> {
    let all = Action::all();
    (0..lanes)
        .map(|l| Case {
            id: format!("random{l}"),
            inputs: (0..m)
                .map(|_| Input {
                    action: all[rng.below(all.len() as u64) as usize].clone(),
                    expect: "either".into(),
                })
                .collect(),
            has_last: false,
            hold: None,
        })
        .collect()
}

/// How long operations hold their locks, return, and how wide a bug's window is, at most.
#[derive(Clone, Copy, Debug)]
pub struct Delays {
    pub hold_us: u64,
    pub post_us: u64,
    pub window_us: u64,
}

/// One run's setup.
#[derive(Clone, Debug)]
pub struct Setup {
    pub bug: Bug,
    pub driver: DriverBug,
    pub seed: u64,
    pub delays: Delays,
    /// After the barrier and the last inputs, give every input once, in a seeded order,
    /// through `Driver`: a refused one is a strict probe of the state there, a taken
    /// one a step (F0004, walks in lanes).
    pub barrier_probes: bool,
}

/// A lane line, with what the experiment knows of it.
#[derive(Clone, Debug)]
struct LineRec {
    lane: usize,
    /// The lane's own clock entry: its return count after this input.
    own: u64,
    /// The clock the line says, every lane's entry (its own included).
    clock: Vec<u64>,
    ticket: u64,
}

/// What a prefix input did.
#[derive(Clone, Debug)]
pub struct InputRec {
    pub case: String,
    pub index: usize,
    pub lane: usize,
    pub returned: &'static str,
    pub line: Option<usize>,
}

/// What a last input did.
#[derive(Clone, Debug)]
pub struct LastRec {
    pub case: String,
    pub expect: String,
    pub returned: &'static str,
    pub line: usize,
}

/// A run's result.
#[derive(Clone, Debug)]
pub struct Run {
    pub k: usize,
    /// Lane edges the clocks claim (each line's latest predecessor in each other lane), and
    /// how many of all the edges they imply the tickets contradict.
    pub edges: usize,
    pub wrong_edges: usize,
    /// Holds of a held schedule that gave up at `HOLD_LIMIT` instead of seeing their
    /// condition: a driver that keeps the rules can't meet some of them.
    pub holds_unmet: usize,
    /// `spock trace`'s exit code: 0 passed, 14 diverged.
    pub exit: i32,
    /// Whether the store's seeded bug did something a correct store couldn't.
    pub manifested: bool,
    pub seconds: f64,
    /// The most candidate (state, cut) pairs at once.
    pub most: u64,
    pub outcomes: BTreeMap<String, String>,
    pub record: Value,
}

fn lane_name(l: usize) -> String {
    format!("l{}", l + 1)
}

fn returned(s: &Stepped) -> &'static str {
    match s {
        Stepped::Took(_) => "took",
        Stepped::Refused(_) => "refused",
        Stepped::Unsupported(_) => "unsupported",
    }
}

/// Runs `cases` dealt to `lanes` (each lane's cases in order) on one store, then the
/// barrier and the last inputs, writes the logs and `run.json` under `dir`, and checks them
/// with `spock trace`.
pub fn run(
    spock: &Path,
    spec: &Path,
    model: &str,
    dir: &Path,
    lanes: &[Vec<Case>],
    setup: &Setup,
) -> Result<Run, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let k = lanes.len();
    let mut rig = Rig::new(setup.bug);
    let counts: Counts = Arc::new(Mutex::new(vec![0u64; k]));
    UNMET.store(0, std::sync::atomic::Ordering::SeqCst);
    let init_obs = rig.observe().map_err(|e| e.to_string())?;

    // The lanes.
    type LaneOut = (
        Vec<String>,
        Vec<LineRec>,
        Vec<InputRec>,
        Vec<(String, bool)>,
    );
    let outs: Vec<LaneOut> = std::thread::scope(|scope| {
        let handles: Vec<_> = lanes
            .iter()
            .enumerate()
            .map(|(l, cases)| {
                let rig = &rig;
                let counts = &counts;
                let setup = setup.clone();
                scope.spawn(move || {
                    let mut rng = Rng::new(setup.seed * 1000 + l as u64 + 1);
                    let mut lines = vec![json!({"state": {}}).to_string()];
                    let mut recs = Vec::new();
                    let mut inputs = Vec::new();
                    let mut appliers = Vec::new();
                    // Each case, and whether all of its prefix was taken.
                    let mut whole = Vec::new();
                    let d = setup.delays;
                    for case in cases {
                        let mut ok = true;
                        if let Some(h) = case.hold {
                            if h.may_time_out {
                                wait_for(h.wait, counts, &rig.store, HOLD_LIMIT);
                            } else {
                                hold(h.wait, counts, &rig.store);
                            }
                        }
                        for (i, input) in case.prefix().iter().enumerate() {
                            if !ok {
                                break;
                            }
                            let timing = Timing {
                                hold: Duration::from_micros(rng.below(d.hold_us + 1)),
                                post: Duration::from_micros(rng.below(d.post_us + 1)),
                                window: Duration::from_micros(d.window_us),
                            };
                            let timing = if case.hold.is_some() { Timing::NONE } else { timing };
                            TIMING.with(|t| t.set(timing));
                            let read = |counts: &Mutex<Vec<u64>>| counts.lock().unwrap().clone();
                            let mut clock = if setup.driver == DriverBug::LateClock {
                                None
                            } else {
                                Some(read(counts))
                            };
                            if setup.driver == DriverBug::EarlyCount {
                                counts.lock().unwrap()[l] += 1;
                            }
                            let applier_hold = case.hold.map_or(Wait::None, |h| h.pre);
                            if !matches!(setup.driver, DriverBug::AckBeforeApply | DriverBug::ApplierWaits) {
                                hold(applier_hold, counts, &rig.store);
                            }
                            let mut pending = None;
                            let stepped = match (&input.action, setup.driver) {
                                (
                                    Action::Deposit { a, n },
                                    DriverBug::AckBeforeApply | DriverBug::ApplierWaits,
                                ) => {
                                    let (store, a, n, t) = (rig.store.clone(), index(a), *n, Rig::timing());
                                    let counts = Arc::clone(counts);
                                    let applier = std::thread::spawn(move || {
                                        if matches!(applier_hold, Wait::None) {
                                            std::thread::sleep(APPLIER_DELAY);
                                        } else {
                                            hold(applier_hold, &counts, &store);
                                        }
                                        store.deposit(a, n, t)
                                    });
                                    if setup.driver == DriverBug::AckBeforeApply {
                                        pending = Some(applier);
                                        Stepped::Took(Shown::default())
                                    } else {
                                        let account = ACCOUNTS[a].clone();
                                        Rig::took(applier.join().unwrap(), |v| {
                                            Shown::default().bal_at(&account, &v)
                                        })
                                    }
                                }
                                _ => dispatch_lanes(rig, &input.action).expect("no driver error"),
                            };
                            if let Some(h) = case.hold {
                                hold(h.post, counts, &rig.store);
                            }
                            if clock.is_none() {
                                clock = Some(read(counts));
                            }
                            let own = {
                                let mut c = counts.lock().unwrap();
                                if setup.driver != DriverBug::EarlyCount {
                                    c[l] += 1;
                                }
                                c[l]
                            };
                            let mut clock = clock.unwrap();
                            clock[l] = own;
                            let mut line = None;
                            if let Stepped::Took(shown) = &stepped {
                                let ticket = TICKET.with(|t| t.get());
                                if let Some(applier) = pending.take() {
                                    appliers.push((recs.len(), applier));
                                }
                                let clk: serde_json::Map<String, Value> = clock
                                    .iter()
                                    .enumerate()
                                    .filter(|(o, c)| *o == l || **c > 0)
                                    .map(|(o, c)| (lane_name(o), json!(c)))
                                    .collect();
                                lines.push(
                                    json!({"action": input.action.name(), "args": input.action.args(),
                                        "state": shown.0, "clock": clk})
                                    .to_string(),
                                );
                                line = Some(lines.len());
                                recs.push(LineRec { lane: l, own, clock: clock.clone(), ticket });
                            } else if case.has_last {
                                // A refused prefix input ends its case (F0004, Mid-run
                                // refusals); random inputs go on.
                                ok = false;
                            }
                            inputs.push(InputRec {
                                case: case.id.clone(),
                                index: i,
                                lane: l,
                                returned: returned(&stepped),
                                line,
                            });
                        }
                        whole.push((case.id.clone(), ok));
                    }
                    // Deposits acked early take effect here, before the barrier; one the
                    // store refused has no place in the true order.
                    for (i, applier) in appliers {
                        let rec: &mut LineRec = &mut recs[i];
                        rec.ticket = match applier.join().unwrap() {
                            Done::Took(_, ticket) => ticket,
                            Done::Refused(_) => 0,
                        };
                    }
                    (lines, recs, inputs, whole)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    // Edges against the true order.
    let recs: Vec<&LineRec> = outs.iter().flat_map(|o| o.1.iter()).collect();
    let (mut edges, mut wrong) = (0, 0);
    for x in &recs {
        for b in 0..k {
            if b == x.lane || x.clock[b] == 0 {
                continue;
            }
            edges += 1;
            for y in recs.iter().filter(|y| y.lane == b && y.own <= x.clock[b]) {
                if y.ticket > x.ticket && x.ticket != 0 {
                    wrong += 1;
                }
            }
        }
    }

    // The barrier and the last inputs, one at a time.
    let finals = counts.lock().unwrap().clone();
    let mut last = vec![json!({"state": init_obs}).to_string()];
    let barrier = rig.observe().map_err(|e| e.to_string())?;
    let clk: serde_json::Map<String, Value> = finals
        .iter()
        .enumerate()
        .map(|(l, c)| (lane_name(l), json!(c)))
        .collect();
    last.push(json!({"stutter": true, "state": barrier, "clock": clk}).to_string());
    let whole: BTreeMap<String, bool> = outs.iter().flat_map(|o| o.3.iter().cloned()).collect();
    let all_cases: Vec<&Case> = lanes.iter().flatten().collect();
    let mut outcomes = BTreeMap::new();
    let mut lasts = Vec::new();
    // The barrier probes' refused lines in `last`.
    let mut probes: Vec<usize> = Vec::new();
    let mut order: Vec<&Case> = all_cases.iter().copied().filter(|c| c.has_last).collect();
    order.sort_by_key(|c| (c.inputs.last().unwrap().expect != "refused", c.id.clone()));
    for case in &all_cases {
        if case.has_last && !whole[&case.id] {
            outcomes.insert(case.id.clone(), "missed".to_string());
        }
    }
    for case in order {
        if !whole[&case.id] {
            continue;
        }
        let input = case.inputs.last().unwrap();
        let applied = dispatch(&mut rig, &input.action).expect("no driver error");
        let (ret, line) = match applied {
            Applied::Took => {
                let obs = rig.observe().map_err(|e| e.to_string())?;
                last.push(
                    json!({"action": input.action.name(), "args": input.action.args(), "state": obs})
                        .to_string(),
                );
                ("took", last.len())
            }
            Applied::Refused(_) => {
                last.push(
                    json!({"refused": true, "action": input.action.name(), "args": input.action.args()})
                        .to_string(),
                );
                let at = last.len();
                let obs = rig.observe().map_err(|e| e.to_string())?;
                last.push(json!({"stutter": true, "state": obs}).to_string());
                ("refused", at)
            }
            Applied::Unsupported(_) => {
                outcomes.insert(case.id.clone(), "skipped".into());
                continue;
            }
        };
        lasts.push(LastRec {
            case: case.id.clone(),
            expect: input.expect.clone(),
            returned: ret,
            line,
        });
    }

    if setup.barrier_probes {
        // In an order drawn from the seed: a taken probe moves the state, so a fixed order
        // would always probe the same inputs in the states earlier probes leave.
        let mut all = Action::all();
        Rng::new(setup.seed * 7919 + 13).shuffle(&mut all);
        for action in all {
            let applied = dispatch(&mut rig, &action).expect("no driver error");
            let (name, args) = (action.name(), action.args());
            match applied {
                Applied::Took => {
                    let obs = rig.observe().map_err(|e| e.to_string())?;
                    last.push(json!({"action": name, "args": args, "state": obs}).to_string());
                }
                Applied::Refused(_) => {
                    last.push(json!({"refused": true, "action": name, "args": args}).to_string());
                    probes.push(last.len());
                    let obs = rig.observe().map_err(|e| e.to_string())?;
                    last.push(json!({"stutter": true, "state": obs}).to_string());
                }
                Applied::Unsupported(_) => {}
            }
        }
    }
    let manifested = rig.store.manifested();
    let unmet = UNMET.load(std::sync::atomic::Ordering::SeqCst);

    // Write the logs and check them.
    let mut args: Vec<String> = vec![
        "trace".into(),
        spec.display().to_string(),
        "--model".into(),
        model.into(),
    ];
    for (l, out) in outs.iter().enumerate() {
        let path = dir.join(format!("{}.jsonl", lane_name(l)));
        std::fs::write(&path, out.0.join("\n") + "\n").map_err(|e| e.to_string())?;
        args.extend([
            "--log".into(),
            format!("{}={}", lane_name(l), path.display()),
        ]);
    }
    let path = dir.join("last.jsonl");
    std::fs::write(&path, last.join("\n") + "\n").map_err(|e| e.to_string())?;
    args.extend(["--log".into(), format!("last={}", path.display())]);
    let refused = lasts.iter().filter(|r| r.returned == "refused").count() + probes.len();
    args.extend([
        "--strict".into(),
        "--max-inconclusive".into(),
        refused.to_string(),
        "--json".into(),
    ]);
    let started = Instant::now();
    let out = Command::new(spock)
        .args(&args)
        .output()
        .map_err(|e| e.to_string())?;
    let seconds = started.elapsed().as_secs_f64();
    let exit = out.status.code().unwrap_or(-1);
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock trace printed no JSON (exit {exit}, {e}): {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    std::fs::write(dir.join("trace.json"), &out.stdout).map_err(|e| e.to_string())?;
    if exit != 0 && exit != 14 {
        return Err(format!(
            "spock trace exit {exit}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }

    // Outcomes (F0004, Aim).
    let verdicts: BTreeMap<u64, String> = report["strict"]["probes"]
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
    for r in &lasts {
        let outcome = if exit != 0 {
            "unjudged"
        } else {
            match (r.expect.as_str(), r.returned) {
                ("refused", "took") => "missed",
                (_, "took") => "as_expected",
                (expect, _) => match verdicts.get(&(r.line as u64)).map(String::as_str) {
                    Some("passed") if expect == "refused" => "as_expected",
                    Some("passed") => "missed",
                    Some("inconclusive") => "inconclusive",
                    _ => "unjudged",
                },
            }
        };
        outcomes.insert(r.case.clone(), outcome.into());
    }

    let record = json!({
        "version": 1,
        "spec": spec.file_name().unwrap().to_string_lossy(),
        "model": model,
        "k": k,
        "seed": setup.seed,
        "bug": setup.bug.name(),
        "driver_bug": setup.driver.name(),
        "lanes": lanes.iter().enumerate().map(|(l, cs)| (lane_name(l), json!(cs.iter().map(|c| &c.id).collect::<Vec<_>>()))).collect::<serde_json::Map<_, _>>(),
        "inputs": outs.iter().flat_map(|o| o.2.iter()).map(|r| {
            let mut v = json!({"case": r.case, "index": r.index, "lane": lane_name(r.lane), "returned": r.returned});
            if let Some(line) = r.line { v["line"] = json!(line); }
            if r.returned == "refused" { v["unjudged"] = json!(true); }
            v
        }).collect::<Vec<_>>(),
        "last": lasts.iter().map(|r| json!({"case": r.case, "expect": r.expect, "returned": r.returned, "line": r.line})).collect::<Vec<_>>(),
        "outcomes": outcomes,
        "trace": {"exit": exit, "report": "trace.json"},
        "truth": {"edges": edges, "wrong_edges": wrong, "bug_manifested": manifested, "holds_unmet": unmet},
    });
    std::fs::write(
        dir.join("run.json"),
        serde_json::to_string_pretty(&record).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(Run {
        k,
        edges,
        wrong_edges: wrong,
        exit,
        holds_unmet: unmet,
        manifested,
        seconds,
        most: report["most"].as_u64().unwrap_or(0),
        outcomes,
        record,
    })
}

/// RFD0016's sequential replay of one case on a fresh store: one trace, the full state
/// observed after every input, `--strict --require-all-fields`, each refusal followed by a
/// stutter-only line with the state after it. Under `AckBeforeApply` deposits go to the
/// applier and the step returns at once, as in lanes. Returns `spock trace`'s exit code.
pub fn replay(
    spock: &Path,
    spec: &Path,
    model: &str,
    dir: &Path,
    case: &Case,
    setup: &Setup,
) -> Result<i32, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut rig = Rig::new(setup.bug);
    let mut lines = vec![json!({"state": rig.observe().map_err(|e| e.to_string())?}).to_string()];
    let mut appliers = Vec::new();
    let mut refusals = 0;
    // Under `AckBeforeApply`, the applier waits until the step's state has been observed,
    // so the catch doesn't rest on the applier being slower than `observe`.
    let mut observed: Option<std::sync::mpsc::Sender<()>> = None;
    for input in &case.inputs {
        let applied = match (&input.action, setup.driver) {
            (Action::Deposit { a, n }, DriverBug::AckBeforeApply | DriverBug::ApplierWaits) => {
                let (store, a, n) = (rig.store.clone(), index(a), *n);
                let (tx, rx) = std::sync::mpsc::channel::<()>();
                let ack_early = setup.driver == DriverBug::AckBeforeApply;
                let applier = std::thread::spawn(move || {
                    if ack_early {
                        let _ = rx.recv_timeout(REQUIRED_LIMIT);
                    } else {
                        std::thread::sleep(APPLIER_DELAY);
                    }
                    store.deposit(a, n, Timing::NONE)
                });
                if ack_early {
                    observed = Some(tx);
                    appliers.push(applier);
                    Applied::Took
                } else {
                    match applier.join().unwrap() {
                        Done::Took(..) => Applied::Took,
                        Done::Refused(why) => Applied::Refused(why.into()),
                    }
                }
            }
            _ => dispatch(&mut rig, &input.action).map_err(|e| e.to_string())?,
        };
        let obs = rig.observe().map_err(|e| e.to_string())?;
        if let Some(tx) = observed.take() {
            let _ = tx.send(());
        }
        let (name, args) = (input.action.name(), input.action.args());
        match applied {
            Applied::Took => {
                lines.push(json!({"action": name, "args": args, "state": obs}).to_string())
            }
            Applied::Refused(_) => {
                refusals += 1;
                lines.push(json!({"refused": true, "action": name, "args": args}).to_string());
                lines.push(json!({"stutter": true, "state": obs}).to_string());
                break;
            }
            Applied::Unsupported(_) => break,
        }
    }
    for applier in appliers {
        let _ = applier.join();
    }
    let path = dir.join("trace.jsonl");
    std::fs::write(&path, lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    let out = Command::new(spock)
        .args([
            "trace",
            &spec.display().to_string(),
            &path.display().to_string(),
            "--model",
            model,
        ])
        .args([
            "--strict",
            "--require-all-fields",
            "--max-stutters",
            &refusals.to_string(),
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let exit = out.status.code().unwrap_or(-1);
    std::fs::write(dir.join("exit"), format!("{exit}\n")).map_err(|e| e.to_string())?;
    if exit != 0 && exit != 14 {
        return Err(format!(
            "spock trace exit {exit}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(exit)
}

/// The bank store as a [`harness::lanes::Rig`]: a correct driver over `bug`, each lane's
/// delays drawn from `seed` as [`run`] draws them (`seed * 1000 + lane + 1`). Barrier probes
/// and held schedules stay in [`run`]; walks go through either.
pub struct LaneRig {
    rig: Rig,
    delays: Delays,
    rngs: Vec<Mutex<Rng>>,
}

impl LaneRig {
    pub fn new(bug: Bug, k: usize, seed: u64, delays: Delays) -> LaneRig {
        LaneRig {
            rig: Rig::new(bug),
            delays,
            rngs: (0..k)
                .map(|l| Mutex::new(Rng::new(seed * 1000 + l as u64 + 1)))
                .collect(),
        }
    }

    /// Whether the store's seeded bug did something a correct store couldn't.
    pub fn manifested(&self) -> bool {
        self.rig.store.manifested()
    }
}

impl harness::lanes::Rig for LaneRig {
    fn step(
        &self,
        lane: usize,
        input: &harness::Input,
    ) -> Result<harness::lanes::Stepped, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args)?;
        let d = self.delays;
        let timing = {
            let mut rng = self.rngs[lane].lock().unwrap();
            Timing {
                hold: Duration::from_micros(rng.below(d.hold_us + 1)),
                post: Duration::from_micros(rng.below(d.post_us + 1)),
                window: Duration::from_micros(d.window_us),
            }
        };
        TIMING.with(|t| t.set(timing));
        let stepped = dispatch_lanes(&self.rig, &action).map_err(|e| e.to_string())?;
        Ok(match stepped {
            Stepped::Took(shown) => harness::lanes::Stepped::Took(Value::Object(shown.0)),
            Stepped::Refused(why) => harness::lanes::Stepped::Refused(why),
            Stepped::Unsupported(why) => harness::lanes::Stepped::Unsupported(why),
        })
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        Ok(json!({"bal": Rig::bal(self.rig.store.snapshot())}))
    }

    fn record(&self) -> Value {
        json!({"bug_manifested": self.manifested()})
    }
}

/// A walk as a lane program: `random_cases`'s inputs, one lane each.
pub fn program(cases: &[Case]) -> harness::lanes::Program {
    cases
        .iter()
        .map(|c| {
            c.inputs
                .iter()
                .map(|i| harness::Input {
                    action: i.action.name().into(),
                    args: i.action.args(),
                })
                .collect()
        })
        .collect()
}
