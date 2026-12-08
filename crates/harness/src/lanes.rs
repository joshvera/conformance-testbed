//! Lane runs (spock F0004): `k` lanes give their inputs to one system at once, each lane
//! writing a log whose lines carry the driver's clock, then one stutter-only barrier line in
//! log `last` with the whole state; `spock trace` checks the logs together.
//!
//! A lane's clock entry for itself is its return count after the line's input (refusals
//! included); its entry for another lane is that lane's return count read before the input
//! was issued. Each line also records, at its return, how many inputs every other lane had
//! *issued* (diagnostic, in the run record only), which is what a shrinker truncates a free
//! lane run by (flaky-target DESIGN.md, section 3).
//!
//! Two modes: [`Mode::Free`], every lane issuing as fast as it returns, and
//! [`Mode::Lockstep`], where each round every lane waits at a barrier of `k` parties, reads
//! the counts, and issues its round's input; a lane with no input left calls [`Rig::idle`]
//! each round instead, so a store that serializes a round itself can wait for every lane.
//!
//! The lane signature ([`lane_signature`]) reads the failing action from `trace.json`'s
//! `frontier` (every blocked head of the furthest cuts), not from `outcome.line`, which
//! names one of them by log order (`specs/tally/gate1/`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Barrier, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};

use crate::{DriverError, Input, Kind, Signature, top_field};

/// What a lane's input did. `Took` carries the fields its step shows, as a trace line's
/// `state` writes them (`{"v[A]": 1}`): the effect is applied when the step returns
/// (driver contract v2).
#[derive(Clone, Debug, PartialEq)]
pub enum Stepped {
    Took(Value),
    Refused(String),
    Unsupported(String),
}

/// A system driven by lanes. Shared by every lane thread.
pub trait Rig: Sync {
    /// Gives `input` to the system from `lane`, and returns once it took effect or was
    /// refused.
    fn step(&self, lane: usize, input: &Input) -> Result<Stepped, DriverError>;
    /// In [`Mode::Lockstep`], what a lane with no input left does each round.
    fn idle(&self, _lane: usize) {}
    /// The whole state, as the model's `state` writes it: the first line of `last`, and
    /// the barrier's.
    fn observe(&self) -> Result<Value, DriverError>;
    /// What only the experiment reads (which seeded bug fired, the dice): written to the run
    /// record, never to a log.
    fn record(&self) -> Value {
        Value::Null
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Free,
    Lockstep,
}

/// A lane program: each lane's inputs, in order.
pub type Program = Vec<Vec<Input>>;

/// A lane's name in logs and clocks: `l1`, `l2`, ...
pub fn lane_name(lane: usize) -> String {
    format!("l{}", lane + 1)
}

/// The log after the lanes: the initial state, the barrier, and anything the caller adds.
pub const LAST: &str = "last";

/// A lane line, as the run record keeps it.
#[derive(Clone, Debug, Serialize)]
pub struct LineRec {
    pub lane: usize,
    /// The input's index in its lane.
    pub index: usize,
    /// The line's number in its lane's log, from 1 (the initial `{"state": {}}`).
    pub line: usize,
    /// The clock the line says: every lane's entry, its own included.
    pub clock: Vec<u64>,
    /// How many inputs each lane had issued when this input returned.
    pub issued: Vec<u64>,
}

/// What one input did.
#[derive(Clone, Debug, Serialize)]
pub struct InputRec {
    pub lane: usize,
    pub index: usize,
    pub returned: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// A lane line's JSON: the input, the fields it shows, and its clock (the own entry always,
/// others only when nonzero).
pub fn line(input: &Input, shown: &Value, lane: usize, clock: &[u64]) -> Value {
    json!({"action": input.action, "args": input.args, "state": shown, "clock": clock_json(lane, clock)})
}

fn clock_json(lane: usize, clock: &[u64]) -> serde_json::Map<String, Value> {
    clock
        .iter()
        .enumerate()
        .filter(|(o, c)| *o == lane || **c > 0)
        .map(|(o, c)| (lane_name(o), json!(c)))
        .collect()
}

/// The stutter-only barrier line: the whole state after every lane returned, and every
/// lane's final count.
pub fn barrier(state: &Value, finals: &[u64]) -> Value {
    let clock: serde_json::Map<String, Value> = finals
        .iter()
        .enumerate()
        .map(|(l, c)| (lane_name(l), json!(c)))
        .collect();
    json!({"stutter": true, "state": state, "clock": clock})
}

/// The lanes' logs and what the run record keeps of them.
#[derive(Clone, Debug, Default)]
pub struct Lanes {
    pub logs: Vec<Vec<Value>>,
    pub lines: Vec<LineRec>,
    pub inputs: Vec<InputRec>,
    /// Every lane's final return count.
    pub finals: Vec<u64>,
}

struct Counts {
    returned: Vec<u64>,
    issued: Vec<u64>,
}

/// Runs `program` on `rig` in `mode`. A refused input writes no line and the lane goes on;
/// an unsupported one ends its lane.
pub fn run_lanes<R: Rig>(rig: &R, program: &Program, mode: Mode) -> Result<Lanes, DriverError> {
    let k = program.len();
    let counts = Mutex::new(Counts {
        returned: vec![0; k],
        issued: vec![0; k],
    });
    let rounds = program.iter().map(Vec::len).max().unwrap_or(0);
    let gate = Barrier::new(k);
    type Out = Result<(Vec<Value>, Vec<LineRec>, Vec<InputRec>), DriverError>;
    let outs: Vec<Out> = std::thread::scope(|s| {
        let handles: Vec<_> = program
            .iter()
            .enumerate()
            .map(|(l, inputs)| {
                let (counts, gate) = (&counts, &gate);
                s.spawn(move || -> Out {
                    let mut log = vec![json!({"state": {}})];
                    let (mut recs, mut ins) = (Vec::new(), Vec::new());
                    let mut stopped = false;
                    for i in 0..if mode == Mode::Lockstep {
                        rounds
                    } else {
                        inputs.len()
                    } {
                        if mode == Mode::Lockstep {
                            gate.wait();
                        }
                        let Some(input) = inputs.get(i).filter(|_| !stopped) else {
                            rig.idle(l);
                            continue;
                        };
                        let clock = {
                            let mut c = counts.lock().unwrap();
                            c.issued[l] += 1;
                            c.returned.clone()
                        };
                        let stepped = rig.step(l, input);
                        let (own, issued) = {
                            let mut c = counts.lock().unwrap();
                            c.returned[l] += 1;
                            (c.returned[l], c.issued.clone())
                        };
                        let stepped = match stepped {
                            Ok(s) => s,
                            Err(e) => {
                                // Keep the other lanes' barrier waits matched before failing.
                                if mode == Mode::Lockstep {
                                    for _ in i + 1..rounds {
                                        gate.wait();
                                        rig.idle(l);
                                    }
                                }
                                return Err(e);
                            }
                        };
                        let mut clock = clock;
                        clock[l] = own;
                        let (returned, at) = match &stepped {
                            Stepped::Took(shown) => {
                                log.push(line(input, shown, l, &clock));
                                recs.push(LineRec {
                                    lane: l,
                                    index: i,
                                    line: log.len(),
                                    clock,
                                    issued,
                                });
                                ("took", Some(log.len()))
                            }
                            Stepped::Refused(_) => ("refused", None),
                            Stepped::Unsupported(_) => {
                                stopped = true;
                                ("unsupported", None)
                            }
                        };
                        ins.push(InputRec {
                            lane: l,
                            index: i,
                            returned,
                            line: at,
                        });
                    }
                    Ok((log, recs, ins))
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut lanes = Lanes {
        finals: counts.into_inner().unwrap().returned,
        ..Lanes::default()
    };
    for out in outs {
        let (log, recs, ins) = out?;
        lanes.logs.push(log);
        lanes.lines.extend(recs);
        lanes.inputs.extend(ins);
    }
    Ok(lanes)
}

/// What `spock trace` said of a set of logs.
#[derive(Clone, Debug)]
pub struct Traced {
    /// 0 matched, 14 diverged (or an invariant failed, 12/13 by `spock`'s exits).
    pub exit: i32,
    pub report: Value,
    pub seconds: f64,
}

/// Writes each `(name, lines)` to `dir/name.jsonl` and checks them together with
/// `spock trace --json` and `extra` arguments; keeps the report as `dir/trace.json`.
pub fn trace_logs(
    spock: &Path,
    spec: &Path,
    model: &str,
    dir: &Path,
    logs: &[(String, Vec<Value>)],
    extra: &[String],
) -> Result<Traced, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut args: Vec<String> = vec![
        "trace".into(),
        spec.display().to_string(),
        "--model".into(),
        model.into(),
    ];
    for (name, lines) in logs {
        let path = dir.join(format!("{name}.jsonl"));
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        args.extend(["--log".into(), format!("{name}={}", path.display())]);
    }
    args.extend(extra.iter().cloned());
    args.push("--json".into());
    let started = Instant::now();
    let out = Command::new(spock)
        .args(&args)
        .output()
        .map_err(|e| format!("running {}: {e}", spock.display()))?;
    let seconds = started.elapsed().as_secs_f64();
    let exit = out.status.code().unwrap_or(-1);
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock trace printed no JSON (exit {exit}, {e}): {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    std::fs::write(dir.join("trace.json"), &out.stdout).map_err(|e| e.to_string())?;
    if !matches!(exit, 0 | 12 | 13 | 14) {
        return Err(format!(
            "spock trace exit {exit}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(Traced {
        exit,
        report,
        seconds,
    })
}

/// The signature's action when the blocked heads of the furthest cuts disagree.
pub const MIXED: &str = "mixed";
/// The signature's action when the barrier line is what no behavior explains.
pub const BARRIER: &str = "barrier";

/// A blocked head of the frontier: a log's next line no state at that cut could take.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Head {
    pub log: String,
    pub line: usize,
}

/// A failing lane run: its signature and the lines it blames.
#[derive(Clone, Debug, Serialize)]
pub struct LaneFailure {
    pub signature: Signature,
    /// Every blocked head of the furthest cuts.
    pub blocked: BTreeSet<Head>,
}

/// The failure a lane run's report shows, or `None` if it matched. The action is the one
/// action every blocked head of the frontier has, [`MIXED`] if they differ, [`BARRIER`] if
/// a blocked head is the barrier (a stutter line of [`LAST`]); the miss kinds and fields come
/// from `outcome` (the kind, `diverged`, or `violated` for an invariant).
pub fn lane_signature(report: &Value, logs: &[(String, Vec<Value>)]) -> Option<LaneFailure> {
    let outcome = &report["outcome"];
    let kind = match outcome["kind"].as_str()? {
        "matches" => return None,
        "diverges" => Kind::Diverged,
        "violated" | "violates" => Kind::Violated(outcome["name"].as_str().unwrap_or("").into()),
        other => Kind::Violated(other.into()),
    };
    let misses = outcome["misses"].as_array().cloned().unwrap_or_default();
    let whys = misses
        .iter()
        .filter_map(|m| {
            m["why"]["kind"]
                .as_str()
                .map(|w| Signature::why(w).to_string())
        })
        .collect();
    let fields = misses
        .iter()
        .flat_map(|m| {
            m["why"]["differences"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|d| d["path"].as_str().map(top_field))
        .collect();
    let mut blocked = BTreeSet::new();
    for cut in report["frontier"].as_array().into_iter().flatten() {
        let matched = |log: &str| {
            cut["matched"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|m| m["log"] == log)
                .and_then(|m| m["events"].as_u64())
                .unwrap_or(0) as usize
        };
        for log in cut["blocked"].as_array().into_iter().flatten() {
            let log = log.as_str().unwrap_or("").to_string();
            let line = matched(&log) + 1;
            blocked.insert(Head { log, line });
        }
    }
    if blocked.is_empty()
        && let (Some(log), Some(line)) = (outcome["log"].as_str(), outcome["line"].as_u64())
    {
        blocked.insert(Head {
            log: log.into(),
            line: line as usize,
        });
    }
    let action_of = |h: &Head| -> String {
        let Some((_, lines)) = logs.iter().find(|(n, _)| *n == h.log) else {
            return BARRIER.into();
        };
        match lines.get(h.line - 1) {
            Some(l) if l["stutter"] == true || h.log == LAST => BARRIER.into(),
            Some(l) => short(l["action"].as_str().unwrap_or("")),
            None => BARRIER.into(),
        }
    };
    let actions: BTreeSet<String> = blocked.iter().map(action_of).collect();
    let action = match actions.len() {
        1 => actions.into_iter().next().unwrap(),
        _ => MIXED.into(),
    };
    Some(LaneFailure {
        signature: Signature {
            kind,
            action,
            whys,
            fields,
        },
        blocked,
    })
}

/// An action's name without its type: `State::incr` is `incr`.
fn short(action: &str) -> String {
    action.rsplit("::").next().unwrap_or(action).to_string()
}

/// Where to run and what to check against.
#[derive(Clone, Debug)]
pub struct Target {
    pub spock: PathBuf,
    pub spec: PathBuf,
    pub model: String,
}

/// One checked lane run.
#[derive(Clone, Debug)]
pub struct LaneRun {
    pub lanes: Lanes,
    /// The initial state, then the barrier.
    pub last: Vec<Value>,
    pub traced: Traced,
    pub failure: Option<LaneFailure>,
    /// The rig's side channel after the run.
    pub record: Value,
}

impl LaneRun {
    /// The blocked lane lines' records (the barrier has none).
    pub fn failing_lines(&self) -> Vec<&LineRec> {
        let Some(f) = &self.failure else {
            return Vec::new();
        };
        self.lanes
            .lines
            .iter()
            .filter(|r| {
                f.blocked
                    .iter()
                    .any(|h| h.log == lane_name(r.lane) && h.line == r.line)
            })
            .collect()
    }

    /// The run record: program, inputs, line clocks, verdict, and the rig's side channel.
    pub fn json(&self, program: &Program, mode: Mode) -> Value {
        json!({
            "version": 1,
            "mode": mode,
            "program": program,
            "inputs": self.lanes.inputs,
            "lines": self.lanes.lines,
            "trace": {"exit": self.traced.exit, "seconds": self.traced.seconds, "report": "trace.json"},
            "failure": self.failure,
            "truth": self.record,
        })
    }
}

/// Runs `program` on `rig`, then the barrier, writes the logs under `dir`, and checks them.
pub fn run<R: Rig>(
    rig: &R,
    program: &Program,
    mode: Mode,
    target: &Target,
    dir: &Path,
) -> Result<LaneRun, String> {
    let init = rig.observe().map_err(|e| e.to_string())?;
    let lanes = run_lanes(rig, program, mode).map_err(|e| e.to_string())?;
    let state = rig.observe().map_err(|e| e.to_string())?;
    let last = vec![json!({"state": init}), barrier(&state, &lanes.finals)];
    let mut logs: Vec<(String, Vec<Value>)> = lanes
        .logs
        .iter()
        .enumerate()
        .map(|(l, log)| (lane_name(l), log.clone()))
        .collect();
    logs.push((LAST.into(), last.clone()));
    let traced = trace_logs(&target.spock, &target.spec, &target.model, dir, &logs, &[])?;
    let failure = lane_signature(&traced.report, &logs);
    Ok(LaneRun {
        lanes,
        last,
        traced,
        failure,
        record: rig.record(),
    })
}

/// Section 3's truncation (b): the program cut after the failing line. In
/// [`Mode::Lockstep`], every lane up to the failing round; in [`Mode::Free`], each lane's
/// inputs issued before the failing line returned (the latest-returning blocked line when
/// several are), its own lane through it. A barrier failure, or a run with no failing lane
/// line, keeps the whole program.
pub fn truncate(program: &Program, run: &LaneRun, mode: Mode) -> Program {
    let failing = run.failing_lines();
    if failing.is_empty()
        || run
            .failure
            .as_ref()
            .is_some_and(|f| f.blocked.iter().any(|h| h.log == LAST))
    {
        return program.clone();
    }
    match mode {
        Mode::Lockstep => {
            let round = failing.iter().map(|r| r.index).max().unwrap();
            program
                .iter()
                .map(|l| l[..l.len().min(round + 1)].to_vec())
                .collect()
        }
        Mode::Free => {
            let keep: Vec<usize> = (0..program.len())
                .map(|b| {
                    failing
                        .iter()
                        .map(|x| {
                            if x.lane == b {
                                x.index + 1
                            } else {
                                x.issued[b] as usize
                            }
                        })
                        .max()
                        .unwrap()
                })
                .collect();
            program
                .iter()
                .zip(keep)
                .map(|(l, n)| l[..l.len().min(n)].to_vec())
                .collect()
        }
    }
}
