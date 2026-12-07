//! Drives the default tier's walks without judging them, for two measurements of the raft-rs
//! experiment. Both take the plan's seeds, walks and steps, and try every probe on a clone in
//! every state with the eval's per-seed seen set, as `harness::replay` drives them; skipping
//! the ~15 `spock trace` calls per state makes 300-step walks affordable. Ignored: the scripts
//! run them.
//!
//! - `coverage` (eval/raftrs/coverage.py, Gap 4): on clean code, where every walk passes, the
//!   implementation runs exactly what the eval runs. `coverage.py --judged` checks this
//!   against the eval test itself.
//! - `infection` (eval/raftrs/infection.py): records, or compares with a recorded clean run,
//!   [`RaftRs::internal`] and the observation after every step and probe, to tell a mutant
//!   that never changes raft-rs's state from one whose change the observation leaves out.

mod common;

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

use common::{Impl, initial, root};
use harness::eval::{Plan, walk_seed};
use harness::shrink::walk;
use harness::{Applied, Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Driver, State};
use serde_json::{Value, json};

#[test]
#[ignore = "eval/raftrs/coverage.py runs it"]
fn coverage() {
    drive(&mut |_, _| {});
}

/// The model walked: `$WALK_MODEL`, else `wide` (the one the driver runs). Coverage and
/// infection data from before Dec 7 04:00 UTC walked `small` on the small driver.
fn walk_model() -> String {
    std::env::var("WALK_MODEL").unwrap_or_else(|_| "wide".into())
}

/// Where a state was reached: `seed/walk/step` after the walk's `step`th input (0 is the
/// initial state), with `/action args` for a probe tried there.
type Event = String;

/// How a run failed to drive its inputs (a refusal of a walk input, a driver error, a panic).
const STOP: &str = "stop";

/// Drives every walk of the plan, calling `seen(event, state)` after each step and probe;
/// `state` is `None` where driving stopped (the event names why).
fn drive(on: &mut dyn FnMut(Event, Option<&Impl>)) {
    let spec = root().join("specs/raftrs/raftrs.spock");
    let init: State = initial(&spec, &walk_model());
    let probes: Vec<Input> = Action::all()
        .iter()
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect();
    let plan = Plan::read(&root());
    for &seed in &plan.seeds {
        let mut seen = HashSet::new();
        for k in 0..plan.walks {
            let (inputs, _) = walk(&spec, &walk_model(), walk_seed(seed, k), plan.steps).expect("spock walk");
            let run = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
                let mut target = Impl(RaftRs::init(&init).map_err(|e| e.0)?);
                probe(&target, &probes, &mut seen, &format!("{seed}/{k}/0"), on)?;
                on(format!("{seed}/{k}/0"), Some(&target));
                for (i, input) in inputs.iter().enumerate() {
                    let at = format!("{seed}/{k}/{}", i + 1);
                    match target.apply(input).map_err(|e| e.0)? {
                        Applied::Took => {}
                        other => return Err(format!("{at}: walk input {input:?} {other:?}")),
                    }
                    on(at.clone(), Some(&target));
                    probe(&target, &probes, &mut seen, &at, on)?;
                }
                Ok(())
            }));
            let stopped = match run {
                Ok(Ok(())) => None,
                Ok(Err(why)) => Some(why),
                Err(p) => Some(format!(
                    "{seed}/{k}: panic {}",
                    p.downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_default()
                )),
            };
            if let Some(why) = stopped {
                on(format!("{STOP} {why}"), None);
            }
            eprintln!("seed {seed} walk {k}: {} steps", inputs.len());
        }
    }
}

/// `harness::replay_probing`'s probe loop without its checks: a key it has seen is skipped, as
/// a probe that passed there would pass again.
fn probe(
    target: &Impl,
    probes: &[Input],
    seen: &mut HashSet<String>,
    at: &str,
    on: &mut dyn FnMut(Event, Option<&Impl>),
) -> Result<(), String> {
    let before = target.observe().map_err(|e| e.0)?;
    for input in probes {
        let key = format!("{}|{}|{}", before, input.action, input.args);
        if !seen.insert(key) {
            continue;
        }
        let mut t = target.clone();
        if !matches!(t.apply(input).map_err(|e| e.0)?, Applied::Unsupported(_)) {
            on(format!("{at}/{} {}", input.action, input.args), Some(&t));
        }
    }
    Ok(())
}

fn hash(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// One event of a recorded run: the observation's hash and each internal field's, in
/// [`RaftRs::internal`]'s key order (a BTreeMap's, the same in every run). A reference line is
/// `event TAB observation TAB field,field,...`, hashes in hex.
struct Record {
    o: u32,
    f: Vec<u32>,
}

fn record(t: &Impl) -> Record {
    let o = hash(&t.observe().expect("observe").to_string()) as u32;
    let f = t.0.internal().values().map(|v| hash(v) as u32).collect();
    Record { o, f }
}

/// `INFECTION_DUMP=EVENT` and `INFECTION_DUMP_OUT=FILE`: write [`RaftRs::internal`] at EVENT,
/// in full, to FILE (eval/raftrs/infection.py --explain).
fn dump(e: &str, t: &Impl) {
    if std::env::var("INFECTION_DUMP").is_ok_and(|d| d == e) {
        let out = std::env::var("INFECTION_DUMP_OUT").expect("INFECTION_DUMP_OUT");
        std::fs::write(out, serde_json::to_string_pretty(&t.0.internal()).unwrap()).unwrap();
    }
}

/// `INFECTION_REF=FILE`: with `INFECTION_OUT` unset, records the run to FILE (the clean run);
/// with `INFECTION_OUT=OUT`, compares the run with FILE and writes a summary to OUT.
#[test]
#[ignore = "eval/raftrs/infection.py runs it"]
fn infection() {
    let reference = std::env::var("INFECTION_REF").expect("INFECTION_REF");
    let spec = root().join("specs/raftrs/raftrs.spock");
    let names: Vec<String> = RaftRs::init(&initial(&spec, &walk_model()))
        .expect("start raft-rs")
        .internal()
        .into_keys()
        .collect();
    let Ok(out) = std::env::var("INFECTION_OUT") else {
        let mut w = BufWriter::new(std::fs::File::create(&reference).expect("create the reference"));
        drive(&mut |e, t| {
            let t = t.unwrap_or_else(|| panic!("the clean run stopped: {e}"));
            dump(&e, t);
            let r = record(t);
            let f: Vec<String> = r.f.iter().map(|h| format!("{h:x}")).collect();
            writeln!(w, "{e}\t{:x}\t{}", r.o, f.join(",")).unwrap();
        });
        return;
    };
    let hex = |s: &str| u32::from_str_radix(s, 16).expect("a hex hash");
    let clean: HashMap<Event, Record> = BufReader::new(std::fs::File::open(&reference).expect("the reference"))
        .lines()
        .map(|l| {
            let l = l.unwrap();
            let mut parts = l.split('\t');
            let e = parts.next().unwrap().to_string();
            let o = hex(parts.next().unwrap());
            let f = parts.next().unwrap().split(',').map(hex).collect();
            (e, Record { o, f })
        })
        .collect();
    let (mut compared, mut unmatched) = (0u64, 0u64);
    let mut first_internal: Option<(Event, Vec<String>)> = None;
    let mut first_observed: Option<Event> = None;
    let mut fields: BTreeMap<String, u64> = BTreeMap::new();
    let mut stops: Vec<String> = vec![];
    drive(&mut |e, t| {
        let Some(t) = t else {
            stops.push(e);
            return;
        };
        let Some(c) = clean.get(&e) else {
            unmatched += 1;
            return;
        };
        compared += 1;
        dump(&e, t);
        let r = record(t);
        let differ: Vec<String> = (0..names.len())
            .filter(|&i| r.f[i] != c.f[i])
            .map(|i| names[i].clone())
            .collect();
        for k in &differ {
            *fields.entry(k.clone()).or_default() += 1;
        }
        if !differ.is_empty() && first_internal.is_none() {
            first_internal = Some((e.clone(), differ));
        }
        if r.o != c.o && first_observed.is_none() {
            first_observed = Some(e);
        }
    });
    let summary: Value = json!({
        "compared": compared,
        "unmatched": unmatched,
        "first_internal": first_internal,
        "first_observed": first_observed,
        "fields": fields,
        "stops": stops,
    });
    std::fs::write(out, serde_json::to_string_pretty(&summary).unwrap()).expect("write the summary");
}
