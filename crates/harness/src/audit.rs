//! Infection audit: where a code change reaches state the oracle never reads.
//!
//! A mutant a walk executes and that still passes either never changed the implementation's
//! state on that walk (not infected), or changed it where neither the driver's `observe` nor
//! the model's check looks (infected, not revealed). The audit tells these apart. It runs the
//! same inputs on the clean implementation (`record`) and on the changed one (`compare`) and,
//! at each event (a walk step or a probe), compares two things:
//!
//! - the observation, the JSON `spock trace` checks (and the input's `Applied`), and
//! - the internals: everything the implementation holds, as the target's
//!   [`Internals::internals`] dumps it, unmapped to the model.
//!
//! A difference in the observation that the eval still passed is one the model allows (an
//! under-constrained model, or a branch the model takes nondeterministically). A difference
//! only in internals is unobserved state: the driver could map it into the observation from
//! another place the implementation keeps it, or the model could grow to hold it. No
//! difference at all is a mutant this walk can't infect.
//!
//! Nothing here judges: no `spock trace` runs. `compare` replays the inputs `record` saved, so
//! it needs no `spock` either.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Applied, DriverError, Input, Target};

/// A target that can dump all of its state, not only what the model has.
pub trait Internals: Target {
    /// Everything the implementation holds that a later step could read, as JSON. Values must
    /// not depend on addresses, hash order or the clock: two runs of the same inputs on the
    /// same code dump the same JSON.
    fn internals(&self) -> Result<Value, DriverError>;
}

/// A walk as `record` saved it: its name and inputs, so `compare` replays the same ones.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Walk {
    pub walk: String,
    pub inputs: Vec<Input>,
}

/// Where an event sits in a run: the walk's index, the step, and the probe's index in the
/// probe list (`None` for the walk's own state). Events are noted in this order.
pub type Place = (usize, usize, Option<usize>);

/// Flattens JSON into `path -> value` leaves. Objects get `.k`; arrays `[i]`, except an
/// array of `[key, value]` pairs (how `spock` writes a map), which gets `.key`.
pub fn flatten(v: &Value) -> BTreeMap<String, String> {
    flatten_at("", v)
}

/// [`flatten`] of `v` as the value at `prefix` of a larger one: its leaves as that one's
/// flatten names them.
pub fn flatten_at(prefix: &str, v: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    go(prefix, v, &mut out);
    out
}

/// The value at a path [`flatten`] names, `node.n1.log[3]`: an object's key, a pair list's
/// key, or an array's index. `None` where no value has that path, as a leaf `.len` doesn't.
pub fn at<'v>(v: &'v Value, path: &str) -> Option<&'v Value> {
    let mut cur = v;
    let mut rest = path;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            let (i, r) = r.split_once(']')?;
            let a = cur.as_array().filter(|a| !pairs(a))?;
            cur = a.get(i.parse::<usize>().ok()?)?;
            rest = r;
            continue;
        }
        let r = if std::ptr::eq(rest, path) {
            rest
        } else {
            rest.strip_prefix('.')?
        };
        let end = r.find(['.', '[']).unwrap_or(r.len());
        let (k, r) = r.split_at(end);
        cur = match cur {
            Value::Object(m) if !m.is_empty() => m.get(k)?,
            Value::Array(a) if pairs(a) => &a.iter().find(|p| key(&p[0]) == k)?[1],
            _ => return None,
        };
        rest = r;
    }
    Some(cur)
}

fn pairs(a: &[Value]) -> bool {
    !a.is_empty()
        && a.iter().all(|x| {
            x.as_array()
                .is_some_and(|p| p.len() == 2 && !p[0].is_array() && !p[0].is_object())
        })
}
fn key(k: &Value) -> String {
    k.as_str().map_or_else(|| k.to_string(), str::to_string)
}
fn go(prefix: &str, v: &Value, out: &mut BTreeMap<String, String>) {
    let join = |k: &str| {
        if prefix.is_empty() {
            k.to_string()
        } else {
            format!("{prefix}.{k}")
        }
    };
    match v {
        Value::Object(m) if !m.is_empty() => {
            for (k, x) in m {
                go(&join(k), x, out);
            }
        }
        Value::Array(a) if pairs(a) => {
            for p in a {
                go(&join(&key(&p[0])), &p[1], out);
            }
        }
        Value::Array(a) if !a.is_empty() => {
            for (i, x) in a.iter().enumerate() {
                go(&format!("{prefix}[{i}]"), x, out);
            }
            out.insert(format!("{prefix}.len"), a.len().to_string());
        }
        other => {
            out.insert(prefix.to_string(), other.to_string());
        }
    }
}

/// The group a leaf is compared in: its first three `.` components, without indices.
/// `node.n1.log[3]` -> `node.n1.log`; `net[5].kind` -> `net`.
pub fn group(path: &str) -> String {
    let head: Vec<&str> = path.splitn(4, '.').take(3).collect();
    let mut g = head.join(".");
    if let Some(i) = g.find('[') {
        g.truncate(i);
    }
    g
}

/// FNV-1a: a hash that is the same in every process and build.
pub(crate) fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A state as hashes per group.
pub fn digest(v: &Value) -> BTreeMap<String, u64> {
    let mut groups: BTreeMap<String, u64> = BTreeMap::new();
    for (path, leaf) in flatten(v) {
        let h = groups.entry(group(&path)).or_insert(0xcbf29ce484222325);
        *h = fnv(&format!("{h:x}{path}={leaf}"));
    }
    groups
}

fn applied_name(a: &Applied) -> &'static str {
    match a {
        Applied::Took => "took",
        Applied::Refused(_) => "refused",
        Applied::Unsupported(_) => "unsupported",
    }
}

/// One event as `record` writes it: one line, `walk step probe applied|obs|internals`, each
/// state as `group-id=hash` pairs; the group names go to `groups.json` at the end.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    place: Place,
    applied: String,
    observed: BTreeMap<usize, u64>,
    internals: BTreeMap<usize, u64>,
}

impl Line {
    fn write(&self) -> String {
        let side = |m: &BTreeMap<usize, u64>| {
            m.iter()
                .map(|(g, h)| format!("{g}={h:x}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let probe = self.place.2.map_or("-".to_string(), |p| p.to_string());
        format!(
            "{} {} {} {}|{}|{}",
            self.place.0,
            self.place.1,
            probe,
            self.applied,
            side(&self.observed),
            side(&self.internals)
        )
    }

    fn read(s: &str) -> Result<Line, String> {
        let bad = || format!("bad audit line: {s}");
        let mut parts = s.split('|');
        let head: Vec<&str> = parts.next().ok_or_else(bad)?.split(' ').collect();
        if head.len() != 4 {
            return Err(bad());
        }
        let num = |x: &str| x.parse::<usize>().map_err(|_| bad());
        let side = |x: Option<&str>| -> Result<BTreeMap<usize, u64>, String> {
            let x = x.ok_or_else(bad)?;
            if x.is_empty() {
                return Ok(BTreeMap::new());
            }
            x.split(',')
                .map(|kv| {
                    let (k, v) = kv.split_once('=').ok_or_else(bad)?;
                    Ok((num(k)?, u64::from_str_radix(v, 16).map_err(|_| bad())?))
                })
                .collect()
        };
        Ok(Line {
            place: (
                num(head[0])?,
                num(head[1])?,
                if head[2] == "-" {
                    None
                } else {
                    Some(num(head[2])?)
                },
            ),
            applied: head[3].to_string(),
            observed: side(parts.next())?,
            internals: side(parts.next())?,
        })
    }
}

/// Group names and their ids, in the order they were first seen.
#[derive(Default)]
pub struct Groups {
    names: Vec<String>,
    ids: HashMap<String, usize>,
}

impl Groups {
    fn id(&mut self, name: &str) -> usize {
        if let Some(&i) = self.ids.get(name) {
            return i;
        }
        self.names.push(name.to_string());
        self.ids.insert(name.to_string(), self.names.len() - 1);
        self.names.len() - 1
    }
}

/// Where a run's events go: saved (`record`) or compared with a saved run (`compare`).
pub enum Audit {
    Record {
        dir: std::path::PathBuf,
        events: BufWriter<std::fs::File>,
        walks: BufWriter<std::fs::File>,
        groups: Groups,
        /// The clean run's own view disagreements (false alarms, if any).
        report: Report,
    },
    Compare {
        base: std::iter::Peekable<std::io::Lines<BufReader<std::fs::File>>>,
        groups: Groups,
        report: Report,
    },
}

/// What `compare` found, over every event of the run.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub events: usize,
    /// The mutant's events the clean run never had (the inputs led somewhere else).
    pub unmatched: usize,
    /// The clean run's events the mutant never had.
    pub missing: usize,
    /// Events whose `Applied` differs.
    pub applied_differs: usize,
    /// Events whose observation differs.
    pub observed_differs: usize,
    /// Events whose internals differ.
    pub internals_differs: usize,
    /// Events whose internals differ while the observation and `Applied` are the same.
    pub hidden_only: usize,
    /// The first event where anything differs: its place and the groups that differ.
    pub first: Option<Value>,
    /// Per internals group, the events where it differs and nothing observed does.
    pub hidden_groups: BTreeMap<String, usize>,
    /// Per observation group, the events where it differs.
    pub observed_groups: BTreeMap<String, usize>,
    /// Events where a view (`crate::views`) disagrees with the observation, and the first.
    pub view_fails: usize,
    pub view_first: Option<Value>,
    /// Per view and path group, the events where it disagrees.
    pub view_groups: BTreeMap<String, usize>,
}

impl Report {
    /// `observed` (some observation or `Applied` differed), `hidden` (only internals did),
    /// `diverged` (the events differ, nothing else did) or `clean` (nothing differed: not
    /// infected on these walks).
    pub fn class(&self) -> &'static str {
        if self.observed_differs > 0 || self.applied_differs > 0 {
            "observed"
        } else if self.internals_differs > 0 {
            "hidden"
        } else if self.unmatched > 0 || self.missing > 0 {
            "diverged"
        } else {
            "clean"
        }
    }

    fn view(&mut self, place: &Place, disagree: &[Value]) {
        if disagree.is_empty() {
            return;
        }
        self.view_fails += 1;
        for d in disagree {
            let g = format!(
                "{}:{}",
                d["view"].as_str().unwrap_or("?"),
                group(d["path"].as_str().unwrap_or("?"))
            );
            *self.view_groups.entry(g).or_default() += 1;
        }
        if self.view_first.is_none() {
            self.view_first = Some(
                json!({"walk": place.0, "step": place.1, "probe": place.2, "disagree": disagree}),
            );
        }
    }

    fn add(&mut self, names: &[String], b: &Line, e: &Line) {
        let diff = |x: &BTreeMap<usize, u64>, y: &BTreeMap<usize, u64>| -> Vec<String> {
            let mut ids: Vec<usize> = x
                .iter()
                .filter(|(k, v)| y.get(*k) != Some(*v))
                .map(|(k, _)| *k)
                .collect();
            ids.extend(y.keys().filter(|k| !x.contains_key(*k)));
            ids.sort_unstable();
            ids.dedup();
            ids.iter()
                .map(|i| names.get(*i).cloned().unwrap_or_else(|| format!("#{i}")))
                .collect()
        };
        let obs = diff(&b.observed, &e.observed);
        let int = diff(&b.internals, &e.internals);
        let applied = b.applied != e.applied;
        if applied {
            self.applied_differs += 1;
        }
        if !obs.is_empty() {
            self.observed_differs += 1;
            for g in &obs {
                *self.observed_groups.entry(g.clone()).or_default() += 1;
            }
        }
        if !int.is_empty() {
            self.internals_differs += 1;
            if obs.is_empty() && !applied {
                self.hidden_only += 1;
                for g in &int {
                    *self.hidden_groups.entry(g.clone()).or_default() += 1;
                }
            }
        }
        if self.first.is_none() && (applied || !obs.is_empty() || !int.is_empty()) {
            self.first = Some(json!({
                "walk": e.place.0, "step": e.place.1, "probe": e.place.2,
                "applied": [b.applied, e.applied], "observed": obs, "internals": int,
            }));
        }
    }
}

impl Audit {
    /// Starts an audit from `AUDIT_MODE` (`record` or `compare`) and `AUDIT_DIR`, or `None`
    /// when `AUDIT_MODE` is unset.
    pub fn from_env() -> Result<Option<Audit>, String> {
        let Ok(mode) = std::env::var("AUDIT_MODE") else {
            return Ok(None);
        };
        let dir = std::path::PathBuf::from(
            std::env::var("AUDIT_DIR").map_err(|_| "AUDIT_DIR is unset".to_string())?,
        );
        match mode.as_str() {
            "record" => {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let open = |name: &str| {
                    std::fs::File::create(dir.join(name))
                        .map(BufWriter::new)
                        .map_err(|e| format!("{name}: {e}"))
                };
                Ok(Some(Audit::Record {
                    events: open("events.txt")?,
                    walks: open("walks.jsonl")?,
                    groups: Groups::default(),
                    report: Report::default(),
                    dir,
                }))
            }
            "compare" => {
                let names: Vec<String> = serde_json::from_str(
                    &std::fs::read_to_string(dir.join("groups.json"))
                        .map_err(|e| format!("groups.json: {e}"))?,
                )
                .map_err(|e| e.to_string())?;
                let mut groups = Groups::default();
                for n in &names {
                    groups.id(n);
                }
                let file = std::fs::File::open(dir.join("events.txt"))
                    .map_err(|e| format!("events.txt: {e}"))?;
                Ok(Some(Audit::Compare {
                    base: BufReader::new(file).lines().peekable(),
                    groups,
                    report: Report::default(),
                }))
            }
            other => Err(format!("AUDIT_MODE {other}: want record or compare")),
        }
    }

    /// The walks `record` saved, for `compare` to replay.
    pub fn walks() -> Result<Vec<Walk>, String> {
        let dir = std::env::var("AUDIT_DIR").map_err(|_| "AUDIT_DIR is unset".to_string())?;
        let file = std::fs::File::open(Path::new(&dir).join("walks.jsonl"))
            .map_err(|e| format!("walks.jsonl: {e}"))?;
        BufReader::new(file)
            .lines()
            .map(|l| {
                serde_json::from_str(&l.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
            })
            .collect()
    }

    pub fn is_record(&self) -> bool {
        matches!(self, Audit::Record { .. })
    }

    /// Saves a walk's inputs (`record` only).
    pub fn walk(&mut self, walk: &str, inputs: &[Input]) -> Result<(), String> {
        if let Audit::Record { walks, .. } = self {
            let line = serde_json::to_string(&Walk {
                walk: walk.to_string(),
                inputs: inputs.to_vec(),
            })
            .map_err(|e| e.to_string())?;
            writeln!(walks, "{line}").map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Notes one event: `target` at `place`, after `applied` (`None` for a walk's start).
    pub fn note<T: Internals>(
        &mut self,
        place: Place,
        applied: Option<&Applied>,
        target: &T,
    ) -> Result<(), DriverError> {
        let seen = target.observe()?;
        let disagree = crate::views::disagreements(&seen, &target.views()?);
        let observed = digest(&seen);
        let internals = digest(&target.internals()?);
        let groups = match self {
            Audit::Record { groups, .. } | Audit::Compare { groups, .. } => groups,
        };
        let mut ids = |m: BTreeMap<String, u64>| -> BTreeMap<usize, u64> {
            m.into_iter().map(|(k, v)| (groups.id(&k), v)).collect()
        };
        let line = Line {
            place,
            applied: applied.map_or("start", applied_name).to_string(),
            observed: ids(observed),
            internals: ids(internals),
        };
        match self {
            Audit::Record { events, report, .. } => {
                report.events += 1;
                report.view(&line.place, &disagree);
                writeln!(events, "{}", line.write()).map_err(|e| DriverError::Broken(e.to_string()))?;
            }
            Audit::Compare {
                base,
                groups,
                report,
            } => {
                report.events += 1;
                report.view(&line.place, &disagree);
                // The clean run's events are in the same order: skip those the mutant never
                // reached, and stop at the first one past this event.
                loop {
                    let Some(Ok(next)) = base.peek() else {
                        report.unmatched += 1;
                        break;
                    };
                    let b = Line::read(next).map_err(DriverError::Broken)?;
                    if b.place < line.place {
                        report.missing += 1;
                        base.next();
                    } else if b.place == line.place {
                        report.add(&groups.names, &b, &line);
                        base.next();
                        break;
                    } else {
                        report.unmatched += 1;
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// Flushes `record`'s files and returns its view report, or returns `compare`'s report.
    pub fn finish(self) -> Result<Option<Report>, String> {
        match self {
            Audit::Record {
                dir,
                mut events,
                mut walks,
                groups,
                report,
            } => {
                events.flush().map_err(|e| e.to_string())?;
                walks.flush().map_err(|e| e.to_string())?;
                std::fs::write(
                    dir.join("groups.json"),
                    serde_json::to_string(&groups.names).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?;
                Ok(Some(report))
            }
            Audit::Compare {
                mut base, report, ..
            } => {
                let mut report = report;
                while base.next().is_some() {
                    report.missing += 1;
                }
                Ok(Some(report))
            }
        }
    }
}

/// The settings [`drive`] reads from the environment: `AUDIT_MODEL` (default `model`),
/// `AUDIT_SEEDS`, `AUDIT_WALKS` (default 10 each), `AUDIT_STEPS` (60); `AUDIT_OUT` for the
/// report (default `AUDIT_DIR/record.json`). `SPOCK_WALK_ARGS` applies to `record`'s walks.
fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Drives the eval's default tier for the audit: `AUDIT_SEEDS` x `AUDIT_WALKS` walks of
/// `model`, every probe tried on a clone in every state with the eval's per-seed seen set,
/// noting each walk state and probe. `record` takes the walks and the initial state from
/// `spock` and saves them; `compare` replays the saved ones. `make` starts the target from
/// the model's initial state (as JSON).
pub fn drive<T: Internals>(spec: &Path, model: &str, probes: &[Input], make: &dyn Fn(&Value) -> T) {
    let mut audit = Audit::from_env()
        .expect("audit")
        .expect("AUDIT_MODE is set");
    let model = std::env::var("AUDIT_MODEL").unwrap_or_else(|_| model.to_string());
    let dir = std::path::PathBuf::from(std::env::var("AUDIT_DIR").expect("AUDIT_DIR"));
    let init_file = dir.join("init.json");
    let walks: Vec<(String, Vec<Input>)> = if audit.is_record() {
        let out = std::process::Command::new(crate::spock())
            .args([
                "walk", "--json", "--steps", "0", "--seed", "0", "--model", &model,
            ])
            .arg(spec)
            .output()
            .expect("spock walk");
        let v: Value = serde_json::from_slice(&out.stdout).expect("walk JSON");
        std::fs::write(&init_file, v["trace"][0]["state"].to_string()).expect("save init");
        let (seeds, per, steps) = (
            env_num("AUDIT_SEEDS", 10),
            env_num("AUDIT_WALKS", 10),
            env_num("AUDIT_STEPS", 60),
        );
        let mut out = vec![];
        for seed in 0..seeds {
            for k in 0..per as u32 {
                let (inputs, _) = crate::shrink::walk(
                    spec,
                    &model,
                    crate::eval::walk_seed(seed, k),
                    steps as u32,
                )
                .expect("spock walk");
                let name = format!("{seed}/{k}");
                audit.walk(&name, &inputs).expect("save walk");
                out.push((name, inputs));
            }
        }
        out
    } else {
        Audit::walks()
            .expect("saved walks")
            .into_iter()
            .map(|w| (w.walk, w.inputs))
            .collect()
    };
    let init: Value =
        serde_json::from_str(&std::fs::read_to_string(&init_file).expect("init.json"))
            .expect("JSON");
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut last_seed = String::new();
    for (w, (name, inputs)) in walks.iter().enumerate() {
        // The eval keeps one seen set per seed.
        let seed = name.split('/').next().unwrap_or_default().to_string();
        if seed != last_seed {
            seen.clear();
            last_seed = seed;
        }
        let mut t = make(&init);
        audit.note((w, 0, None), None, &t).expect("note");
        probe_all(&mut audit, (w, 0), &t, probes, &mut seen);
        for (i, input) in inputs.iter().enumerate() {
            let applied = match t.apply(input) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("walk {name} step {}: driver error {e:?}", i + 1);
                    break;
                }
            };
            audit
                .note((w, i + 1, None), Some(&applied), &t)
                .expect("note");
            probe_all(&mut audit, (w, i + 1), &t, probes, &mut seen);
        }
    }
    if let Some(report) = audit.finish().expect("finish") {
        let out = std::env::var("AUDIT_OUT")
            .unwrap_or_else(|_| dir.join("record.json").display().to_string());
        let mut v = serde_json::to_value(&report).expect("report");
        v["class"] = report.class().into();
        std::fs::write(out, serde_json::to_string_pretty(&v).expect("json")).expect("write report");
    }
}

/// The eval's probe loop: every input from this state on a clone, skipping a state and input
/// this seed has probed before.
fn probe_all<T: Internals>(
    audit: &mut Audit,
    (w, step): (usize, usize),
    t: &T,
    probes: &[Input],
    seen: &mut std::collections::HashSet<String>,
) {
    let Ok(before) = t.observe() else { return };
    for (p, input) in probes.iter().enumerate() {
        if !seen.insert(format!("{}|{}|{}", before, input.action, input.args)) {
            continue;
        }
        let mut c = t.clone();
        match c.apply(input) {
            Ok(a) => audit.note((w, step, Some(p)), Some(&a), &c).expect("note"),
            Err(e) => eprintln!("walk {w} step {step} probe {input:?}: driver error {e:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatten_maps_and_groups() {
        let v = json!({"node": [["n1", {"log": [1, 2]}]], "net": [{"kind": "A"}]});
        let f = flatten(&v);
        assert_eq!(f.get("node.n1.log[1]").map(String::as_str), Some("2"));
        assert_eq!(f.get("node.n1.log.len").map(String::as_str), Some("2"));
        assert_eq!(group("node.n1.log[1]"), "node.n1.log");
        assert_eq!(group("net[0].kind"), "net");
        assert_eq!(group("nodes.N1.raft/prs[2]"), "nodes.N1.raft/prs");
    }

    #[test]
    fn lines_round_trip() {
        let l = Line {
            place: (3, 7, Some(2)),
            applied: "took".into(),
            observed: [(0, 0xabc), (4, 1)].into_iter().collect(),
            internals: BTreeMap::new(),
        };
        assert_eq!(Line::read(&l.write()).unwrap(), l);
        let start = Line {
            place: (0, 0, None),
            ..l
        };
        assert_eq!(Line::read(&start.write()).unwrap(), start);
    }

    #[test]
    fn classes() {
        let names: Vec<String> = vec!["x".into(), "y".into()];
        let mk = |o: u64, i: u64| Line {
            place: (0, 1, None),
            applied: "took".into(),
            observed: [(0, o)].into_iter().collect(),
            internals: [(1, i)].into_iter().collect(),
        };
        let mut r = Report::default();
        r.add(&names, &mk(1, 2), &mk(1, 2));
        assert_eq!(r.class(), "clean");
        r.add(&names, &mk(1, 2), &mk(1, 3));
        assert_eq!(r.class(), "hidden");
        assert_eq!(r.hidden_groups.get("y"), Some(&1));
        r.add(&names, &mk(1, 2), &mk(9, 2));
        assert_eq!(r.class(), "observed");
    }
}
