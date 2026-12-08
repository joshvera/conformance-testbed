//! Replays behaviors the checker generates against the ring buffer and checks what it
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! The generated tiers (a shortest behavior per action, and per guard) are short; the
//! buffer's bugs need several inputs, which random walks reach (`shrink_walks`).

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use ring_driver::Buffer;
use ring_driver::generated::{Action, Driver, State, dispatch};
use serde_json::Value;

const MODEL: &str = "small";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/ring/ring.spock")
}

#[derive(Clone)]
struct Impl(Buffer);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(ring_driver::generated::DriverError))? {
                ring_driver::generated::Applied::Took => harness::Applied::Took,
                ring_driver::generated::Applied::Refused(why) => harness::Applied::Refused(why),
                ring_driver::generated::Applied::Unsupported(why) => {
                    harness::Applied::Unsupported(why)
                }
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(ring_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }
}

/// Every input of `small`, as the generated `Action::all()` lists them.
fn probes() -> Vec<Input> {
    Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect()
}

fn run(witnesses: &[Witness], init: &State, probes: &[Input], strict: bool) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let target = Impl(Buffer::init(init).expect("start the implementation"));
        let verdict =
            harness::replay(&spec(), MODEL, target, w, probes, strict, &mut seen).expect("spock");
        eprintln!("{:<26} {} steps  {verdict}", w.action, w.inputs.len());
        if let Verdict::Fail(failure) = &verdict {
            eprintln!("  signature: {}", failure.signature());
            failed.push(w.action.clone());
        }
    }
    failed
}

fn init() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    (init, cover.witnesses)
}

#[test]
fn every_action_witness_conforms() {
    let (init, witnesses) = init();
    assert_eq!(witnesses.len(), 3);
    let failed = run(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Guard witnesses from `spock check --cover guards`, strict, with every input probed
/// after every step.
#[test]
fn every_guard_witness_conforms_strictly_under_probes() {
    let (init, mut witnesses) = init();
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    let failed = run(&witnesses, &init, &probes(), true);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", MODEL])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let checked_in = include_str!("../src/generated.rs");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        checked_in,
        "regenerate src/generated.rs"
    );
}

/// Random walks of `small` (`spock walk`), each replayed strictly; the first failing walks
/// are shrunk. Run by `cargo xtask shrink ring`, configured by `cargo xtask shrink`'s flags (see
/// `harness::shrink::Plan::from_env`).
#[test]
#[ignore = "slow: cargo xtask shrink runs it"]
fn shrink_walks() {
    let (init, _) = init();
    let make = || Impl(Buffer::init(&init).expect("start the implementation"));
    let plan = harness::shrink::Plan::from_env();
    let records = harness::shrink::walks(&spec(), MODEL, &make, &probes(), &plan).expect("spock");
    harness::shrink::emit(&records);
}

/// The golden pins (`cargo xtask golden`: one shrunk case per mutant, with its passing input)
/// pass on the correct implementation, and the model still takes their inputs.
#[test]
fn golden_pins_pass() {
    let (init, _) = init();
    let make = || Impl(Buffer::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../xtask/golden/ring");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Pinned cases of real bugs (`pins/`, written by `cargo xtask pin ring`), with their passing
/// inputs: committed with the fix, they pass from then on, and the model still takes them.
#[test]
fn pinned_cases_pass() {
    let (init, _) = init();
    let make = || Impl(Buffer::init(&init).expect("start the implementation"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pins");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, false).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// Each pin under the plan's `pins` fails with the signature its read records, and its passing
/// input passes: `cargo xtask golden check` runs this under each mutant.
#[test]
#[ignore = "cargo xtask golden runs it"]
fn pinned_cases_show_their_bug() {
    let (init, _) = init();
    let make = || Impl(Buffer::init(&init).expect("start the implementation"));
    let root = harness::shrink::Plan::from_env()
        .pins
        .expect("a plan with pins (cargo xtask golden)");
    let outcomes = harness::pin::check(&spec(), MODEL, &make, &root, true).expect("spock");
    harness::pin::assert_ok(&root, outcomes);
}

/// The true shortest failing input, by trying every input sequence up to `RING_DEPTH` (6)
/// against a reference of the spec, in order of length. A failure is an observation that
/// differs from the reference after a step the reference takes, or a step the reference
/// doesn't take that the buffer takes, or the reverse. Prints `SHORTEST n: inputs`.
#[test]
#[ignore = "brute force: the ground truth for cargo xtask shrink ring"]
fn shortest_failure() {
    let init = State {
        cap: 0,
        items: vec![],
        out: -1,
    };
    let all = Action::all();
    let reference = |s: &State, a: &Action| -> Option<State> {
        match a {
            Action::New { n } => Some(State {
                cap: *n,
                items: vec![],
                out: -1,
            }),
            Action::Put { x } if s.cap > 0 && (s.items.len() as i64) < s.cap => {
                let mut items = s.items.clone();
                items.push(*x);
                Some(State {
                    cap: s.cap,
                    items,
                    out: -1,
                })
            }
            Action::Get if !s.items.is_empty() => Some(State {
                cap: s.cap,
                items: s.items[1..].to_vec(),
                out: s.items[0],
            }),
            _ => None,
        }
    };
    let fails = |inputs: &[&Action]| -> bool {
        let mut model = init.clone();
        let mut sut = Buffer::init(&init).unwrap();
        for a in inputs {
            let next = reference(&model, a);
            let took =
                dispatch(&mut sut, a).expect("the driver") == ring_driver::generated::Applied::Took;
            match next {
                None if took => return true,
                None => return false,
                Some(_) if !took => return true,
                Some(m) => {
                    model = m;
                    let o = sut.observe().expect("observe");
                    if (o.cap, o.items, o.out)
                        != (Some(model.cap), Some(model.items.clone()), Some(model.out))
                    {
                        return true;
                    }
                }
            }
        }
        false
    };
    let depth: usize = std::env::var("RING_DEPTH")
        .ok()
        .and_then(|d| d.parse().ok())
        .unwrap_or(6);
    let mut seqs: Vec<Vec<&Action>> = vec![vec![]];
    for len in 1..=depth {
        seqs = seqs
            .iter()
            .flat_map(|s| {
                all.iter()
                    .map(move |a| s.iter().copied().chain([a]).collect())
            })
            .collect();
        if let Some(s) = seqs.iter().find(|s| fails(s)) {
            println!("SHORTEST {len}: {s:?}");
            return;
        }
    }
    println!("SHORTEST none up to {depth}");
}
