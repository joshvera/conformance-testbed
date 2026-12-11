//! `cargo xtask eval`: the evidence program (plan Phase 3a). Which generated-test families earn
//! their place, measured on mutants nobody chose: cargo-mutants' own, frozen before any run.
//! The rule is pre-registered in `eval/RULE.md`; this file only carries it out.
//!
//! - `freeze PROTOCOL`: lists cargo-mutants' mutants of the protocol's implementation file,
//!   marks those that don't compile, and writes `eval/mutants/PROTOCOL.json`. The seeded
//!   mutants (`cargo xtask mutants`) go to `eval/mutants/PROTOCOL-seeded.json`, reported only.
//! - `measure PROTOCOL`: on the clean implementation, generates and freezes each family's
//!   witnesses (`eval/witnesses/PROTOCOL/`), and times them and the default tier's walks
//!   (`eval/measure/PROTOCOL.jsonl`). Any failure here is a false alarm and stops the eval.
//! - `run PROTOCOL [--set machine|seeded] [--shard K/N] [--mutant ID...]`: each mutant in a
//!   scratch copy, never in this tree, one process per mutant with a time limit;
//!   `eval/runs/PROTOCOL/ID.jsonl`.
//! - `report`: folds every run into `eval/report.md` and applies the rule.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Mutant as Seeded;

/// The pre-registered parameters (eval/RULE.md). Flags may change them only for a smoke run;
/// a run with other values is refused by `report`.
pub const SEEDS: u64 = 10;
pub const WALKS: u32 = 10;
pub const STEPS: u32 = 60;
/// The pool must hold this many compiling mutants over at least `MIN_TARGETS` targets.
pub const MIN_MUTANTS: usize = 200;
pub const MIN_TARGETS: usize = 8;
/// A family: this many counted kills in the pool, from at least `FAMILY_TARGETS` targets,
/// none supplying more than half.
pub const FAMILY_KILLS: usize = 4;
pub const FAMILY_TARGETS: usize = 3;
/// A write operator: this many counted kills from at least `OPERATOR_TARGETS` targets.
pub const OPERATOR_KILLS: usize = 2;
pub const OPERATOR_TARGETS: usize = 2;
/// A mutant's run may take this many times its clean cost, plus `TIMEOUT_SLACK`.
pub const TIMEOUT_FACTOR: f64 = 5.0;
pub const TIMEOUT_SLACK: Duration = Duration::from_secs(300);

#[derive(Parser)]
#[command(name = "cargo xtask eval")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List and freeze cargo-mutants' mutants of a protocol.
    Freeze {
        protocol: Protocol,
        #[command(flatten)]
        roots: Roots,
    },
    /// Generate and time each family's witnesses and the default tier on the clean
    /// implementation.
    Measure {
        protocol: Protocol,
        #[command(flatten)]
        roots: Roots,
        /// The default tier's seeds (pre-registered: 10).
        #[arg(long, default_value_t = SEEDS)]
        seeds: u64,
        /// Base walks per seed (pre-registered).
        #[arg(long, default_value_t = WALKS)]
        walks: u32,
        /// Seeds walked at once, one thread each (pre-registered: 1, or 10 for Multi-Paxos and
        /// Raft on a machine with 10 idle cores).
        #[arg(long, default_value_t = 1)]
        threads: usize,
    },
    /// Run each mutant of a frozen set in a scratch copy.
    Run {
        protocol: Protocol,
        #[command(flatten)]
        roots: Roots,
        #[arg(long, value_enum, default_value_t = Set::Machine)]
        set: Set,
        /// Run only shard K of N (from 1), for parallel CI jobs.
        #[arg(long, value_parser = parse_shard)]
        shard: Option<(usize, usize)>,
        /// Run only these mutant ids.
        #[arg(long = "mutant")]
        mutants: Vec<String>,
        /// Skip mutants that already have a finished run.
        #[arg(long)]
        resume: bool,
    },
    /// Fold every run into eval/report.md and apply the rule.
    Report,
}

#[derive(clap::Args)]
struct Roots {
    /// The raft-vote-testbed checkout, for `raft`.
    #[arg(long, default_value = "../raft-vote-testbed")]
    raft_root: PathBuf,
}

fn parse_shard(s: &str) -> Result<(usize, usize), String> {
    let (k, n) = s.split_once('/').ok_or("expected K/N")?;
    let (k, n): (usize, usize) = (
        k.parse().map_err(|e| format!("{e}"))?,
        n.parse().map_err(|e| format!("{e}"))?,
    );
    if k == 0 || k > n {
        return Err(format!("shard {k} of {n}: K must be in 1..=N"));
    }
    Ok((k, n))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Paxos,
    Multipaxos,
    Raft,
    Ring,
    Circbuf,
    Inbox,
    Memref,
    Unrelated,
    Abp,
    TwoPhase,
    Kvs,
    RaftRs,
    /// raft-rs again, mutated where the application meets `RawNode` (the Ready protocol)
    /// and `MemStorage`: `raw_node.rs`, `raft_log.rs`, `storage.rs`.
    RaftRsReady,
}

impl Protocol {
    /// Whether the target is in the pool that decides (Multi-Paxos and Raft only confirm).
    pub fn pooled(self) -> bool {
        // The Ready-boundary set is a case study (F0014), outside the pre-registered pool.
        self != Protocol::RaftRsReady
    }

    /// The tier the report groups counted kills by, from the cover model's state count.
    pub fn tier(self) -> &'static str {
        match self {
            Protocol::Paxos => "medium",
            Protocol::Inbox
            | Protocol::Kvs
            | Protocol::Multipaxos
            | Protocol::Raft
            | Protocol::RaftRs
            | Protocol::RaftRsReady => "large",
            _ => "small",
        }
    }

    pub const ALL: [Protocol; 13] = [
        Protocol::Paxos,
        Protocol::Multipaxos,
        Protocol::Raft,
        Protocol::Ring,
        Protocol::Circbuf,
        Protocol::Inbox,
        Protocol::Memref,
        Protocol::Unrelated,
        Protocol::Abp,
        Protocol::TwoPhase,
        Protocol::Kvs,
        Protocol::RaftRs,
        Protocol::RaftRsReady,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Set {
    /// cargo-mutants' mutants: the ones the rule decides on.
    Machine,
    /// The hand-seeded mutants of `cargo xtask mutants`: reported, never counted.
    Seeded,
}

impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Protocol::Paxos => "paxos",
            Protocol::Multipaxos => "multipaxos",
            Protocol::Raft => "raft",
            Protocol::Ring => "ring",
            Protocol::Circbuf => "circbuf",
            Protocol::Inbox => "inbox",
            Protocol::Memref => "memref",
            Protocol::Unrelated => "unrelated",
            Protocol::Abp => "abp",
            Protocol::TwoPhase => "two_phase",
            Protocol::Kvs => "kvs",
            Protocol::RaftRs => "raftrs",
            Protocol::RaftRsReady => "raftrs_ready",
        }
    }

    /// The protocol whose clean measurement (budget, seeds, family witnesses) this one's
    /// mutants run with: the same driver and spec measure once.
    fn measured_as(self) -> Protocol {
        match self {
            Protocol::RaftRsReady => Protocol::RaftRs,
            p => p,
        }
    }

    /// The repository the protocol lives in.
    fn root(self, roots: &Roots) -> PathBuf {
        match self {
            Protocol::Raft => std::fs::canonicalize(&roots.raft_root).unwrap_or_else(|e| {
                panic!("raft-vote-testbed at {}: {e}", roots.raft_root.display())
            }),
            _ => crate::root().canonicalize().unwrap(),
        }
    }

    /// The implementation files cargo-mutants mutates, and their package.
    fn target(self) -> (&'static [&'static str], &'static str) {
        match self {
            Protocol::Paxos => (&["crates/consensus/src/paxos.rs"], "consensus"),
            Protocol::Multipaxos => (&["crates/consensus/src/multipaxos.rs"], "consensus"),
            Protocol::Raft => (&["crates/raft/src/lib.rs"], "raft"),
            Protocol::Ring => (&["crates/consensus/src/ring.rs"], "consensus"),
            Protocol::Circbuf => (&["crates/consensus/src/circbuf.rs"], "consensus"),
            Protocol::Inbox => (&["crates/consensus/src/inbox.rs"], "consensus"),
            Protocol::Memref => (&["crates/consensus/src/memref.rs"], "consensus"),
            Protocol::Unrelated => (&["crates/consensus/src/unrelated.rs"], "consensus"),
            Protocol::Abp => (&["crates/consensus/src/abp.rs"], "consensus"),
            Protocol::TwoPhase => (&["crates/consensus/src/two_phase.rs"], "consensus"),
            Protocol::Kvs => (&["crates/consensus/src/kvs.rs"], "consensus"),
            Protocol::RaftRs => (&["vendor/raft-rs/src/raft.rs"], "raft"),
            Protocol::RaftRsReady => (
                &[
                    "vendor/raft-rs/src/raw_node.rs",
                    "vendor/raft-rs/src/raft_log.rs",
                    "vendor/raft-rs/src/storage.rs",
                ],
                "raft",
            ),
        }
    }

    /// The package whose `tests/eval.rs` runs the eval.
    fn driver(self) -> &'static str {
        match self {
            Protocol::Paxos => "paxos-driver",
            Protocol::Multipaxos => "multipaxos-driver",
            Protocol::Raft => "raft-driver",
            Protocol::Ring => "ring-driver",
            Protocol::Circbuf => "circbuf-driver",
            Protocol::Inbox => "inbox-driver",
            Protocol::Memref => "memref-driver",
            Protocol::Unrelated => "unrelated-driver",
            Protocol::Abp => "abp-driver",
            Protocol::TwoPhase => "two-phase-driver",
            Protocol::Kvs => "kvs-driver",
            Protocol::RaftRs | Protocol::RaftRsReady => "raftrs-driver",
        }
    }
}

/// How a mutant changes the implementation file.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Change {
    /// A unified diff from cargo-mutants.
    Diff { diff: String },
    /// A text replacement (the seeded mutants).
    Replace { from: String, to: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct FrozenMutant {
    id: String,
    name: String,
    genre: Option<String>,
    /// Whether it compiles (cargo-mutants `--check`); one that doesn't is never run.
    viable: bool,
    /// The file the change is to, when the set mutates more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    change: Change,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MutantSet {
    protocol: Protocol,
    /// What made the set.
    tool: String,
    /// The implementation repository's commit when frozen.
    source_commit: String,
    file: String,
    mutants: Vec<FrozenMutant>,
}

fn eval_dir() -> PathBuf {
    crate::root().join("eval")
}

fn set_path(p: Protocol, set: Set) -> PathBuf {
    eval_dir().join("mutants").join(match set {
        Set::Machine => format!("{}.json", p.name()),
        Set::Seeded => format!("{}-seeded.json", p.name()),
    })
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> T {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn write_json<T: Serialize>(path: &Path, value: &T) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(value).unwrap() + "\n")
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

fn git_head(root: &Path) -> String {
    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .expect("run git");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn seeded(p: Protocol) -> &'static [Seeded] {
    match p {
        Protocol::Paxos => crate::PAXOS_MUTANTS,
        Protocol::Multipaxos => crate::MULTIPAXOS_MUTANTS,
        Protocol::Ring => crate::RING_MUTANTS,
        Protocol::Inbox => crate::INBOX_MUTANTS,
        Protocol::Circbuf => crate::CIRCBUF_MUTANTS,
        Protocol::Memref => crate::MEMREF_MUTANTS,
        Protocol::Unrelated => crate::UNRELATED_MUTANTS,
        Protocol::RaftRs => crate::RAFTRS_MUTANTS,
        Protocol::Raft
        | Protocol::Abp
        | Protocol::TwoPhase
        | Protocol::Kvs
        | Protocol::RaftRsReady => &[],
    }
}

fn freeze(p: Protocol, roots: &Roots) -> ExitCode {
    let root = p.root(roots);
    let (files, package) = p.target();
    let file_args: Vec<&str> = files.iter().flat_map(|f| ["--file", *f]).collect();
    let version = Command::new("cargo")
        .args(["mutants", "--version"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if version.is_empty() {
        eprintln!("cargo-mutants is not installed: cargo install --locked cargo-mutants");
        return ExitCode::FAILURE;
    }
    let listed = Command::new("cargo")
        .args(["mutants", "--list", "--json", "--diff"])
        .args(&file_args)
        .args(["-p", package])
        .current_dir(&root)
        .output()
        .expect("run cargo mutants --list");
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let listed: Vec<Value> = serde_json::from_slice(&listed.stdout).expect("cargo mutants JSON");
    // Which compile: cargo-mutants' own check, in its own scratch copy.
    let out_dir = std::env::temp_dir().join(format!("eval-freeze-{}", p.name()));
    let _ = std::fs::remove_dir_all(&out_dir);
    let status = Command::new("cargo")
        .args(["mutants", "--check", "--no-shuffle"])
        .args(&file_args)
        .args(["-p", package, "--output"])
        .arg(&out_dir)
        .current_dir(&root)
        .stdout(Stdio::null())
        .status()
        .expect("run cargo mutants --check");
    // cargo-mutants exits nonzero when mutants are missed; outcomes.json is what counts.
    let _ = status;
    let outcomes: Value = read_json(&out_dir.join("mutants.out/outcomes.json"));
    let unviable: BTreeSet<String> = outcomes["outcomes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["summary"] == "Unviable")
        .filter_map(|o| o["scenario"]["Mutant"]["name"].as_str().map(str::to_string))
        .collect();
    let mutants: Vec<FrozenMutant> = listed
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let name = m["name"].as_str().unwrap_or_default().to_string();
            FrozenMutant {
                id: format!("{}-{i:03}", p.name()),
                viable: !unviable.contains(&name),
                genre: m["genre"].as_str().map(str::to_string),
                name,
                file: (files.len() > 1).then(|| m["file"].as_str().unwrap_or_default().to_string()),
                change: Change::Diff {
                    diff: m["diff"].as_str().unwrap_or_default().to_string(),
                },
            }
        })
        .collect();
    let viable = mutants.iter().filter(|m| m.viable).count();
    let set = MutantSet {
        protocol: p,
        tool: version,
        source_commit: git_head(&root),
        file: files.join(", "),
        mutants,
    };
    write_json(&set_path(p, Set::Machine), &set);
    println!(
        "{}: {} mutants, {viable} compile ({})",
        p.name(),
        set.mutants.len(),
        if p.pooled() {
            "pooled"
        } else {
            "confirmation only"
        }
    );
    let seeded: Vec<FrozenMutant> = seeded(p)
        .iter()
        .map(|m| FrozenMutant {
            id: format!("{}-seeded-{}", p.name(), m.name),
            name: format!("{}: {}", m.name, m.bug),
            genre: None,
            viable: true,
            file: None,
            change: Change::Replace {
                from: m.from.to_string(),
                to: m.to.to_string(),
            },
        })
        .collect();
    if !seeded.is_empty() {
        write_json(
            &set_path(p, Set::Seeded),
            &MutantSet {
                protocol: p,
                tool: "cargo xtask mutants (hand-seeded)".into(),
                source_commit: git_head(&root),
                file: files.join(", "),
                mutants: seeded,
            },
        );
    }
    ExitCode::SUCCESS
}

/// A copy of a repository's tracked files, where mutants are applied: the real tree is never
/// written, so a killed run can't leave it mutated.
struct Scratch {
    dir: PathBuf,
    target_dir: PathBuf,
    /// Each implementation file (relative to the repository), and its clean text.
    originals: Vec<(String, String)>,
}

impl Scratch {
    fn new(p: Protocol, root: &Path, slot: &str) -> Scratch {
        let base = crate::root().join("target/eval");
        let dir = base.join(format!("scratch-{}-{slot}", p.name()));
        let _ = std::fs::remove_dir_all(&dir);
        let files = Command::new("git")
            .args([
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ])
            .current_dir(root)
            .output()
            .expect("run git ls-files");
        for f in files.stdout.split(|b| *b == 0).filter(|f| !f.is_empty()) {
            let rel = Path::new(std::str::from_utf8(f).unwrap());
            let to = dir.join(rel);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(root.join(rel), &to)
                .unwrap_or_else(|e| panic!("copy {}: {e}", rel.display()));
        }
        let originals = p
            .target()
            .0
            .iter()
            .map(|f| (f.to_string(), std::fs::read_to_string(dir.join(f)).unwrap()))
            .collect();
        Scratch {
            dir,
            target_dir: base.join(format!("target-{}-{slot}", p.name())),
            originals,
        }
    }

    /// Puts the implementation files back and applies `m`'s change to its file (the only
    /// file, unless the set names one); an error when it doesn't apply.
    fn apply(&self, m: Option<&FrozenMutant>) -> Result<(), String> {
        for (f, text) in &self.originals {
            std::fs::write(self.dir.join(f), text).unwrap();
        }
        let Some(m) = m else { return Ok(()) };
        let (rel, original) = match &m.file {
            None => &self.originals[0],
            Some(f) => self
                .originals
                .iter()
                .find(|(g, _)| g == f)
                .ok_or_else(|| format!("{f} is not a file of the set"))?,
        };
        let file = self.dir.join(rel);
        match &m.change {
            Change::Replace { from, to } => {
                if original.matches(from.as_str()).count() != 1 {
                    return Err(format!("`{from}` must occur once"));
                }
                std::fs::write(&file, original.replace(from.as_str(), to)).unwrap();
                Ok(())
            }
            Change::Diff { diff } => {
                let mut child = Command::new("patch")
                    .args([
                        "--silent",
                        "--forward",
                        "--no-backup-if-mismatch",
                        "-r",
                        "-",
                    ])
                    .arg(&file)
                    .stdin(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("run patch: {e}"))?;
                use std::io::Write;
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(diff.as_bytes())
                    .unwrap();
                let status = child.wait().unwrap();
                if status.success() {
                    Ok(())
                } else {
                    Err("the diff doesn't apply".into())
                }
            }
        }
    }

    fn cargo(&self, driver: &str) -> Command {
        let mut cmd = Command::new(env!("CARGO"));
        cmd.args(["test", "--quiet", "-p", driver, "--test", "eval"])
            .current_dir(&self.dir)
            .env("CARGO_TARGET_DIR", &self.target_dir);
        cmd
    }

    fn build(&self, driver: &str) -> Result<(), String> {
        let out = self
            .cargo(driver)
            .arg("--no-run")
            .output()
            .expect("run cargo test --no-run");
        if out.status.success() {
            Ok(())
        } else {
            let log = String::from_utf8_lossy(&out.stderr);
            Err(log.lines().rev().take(20).collect::<Vec<_>>().join("\n"))
        }
    }

    fn write_plan(&self, plan: &Value) {
        std::fs::write(self.dir.join("eval-plan.json"), plan.to_string()).unwrap();
    }

    /// Runs the eval test; `None` when it ran past `limit` and was killed.
    fn run(&self, driver: &str, limit: Duration) -> Option<bool> {
        use std::os::unix::process::CommandExt;
        let log = std::fs::File::create(self.dir.join("eval.log")).unwrap();
        let mut child = self
            .cargo(driver)
            .args(["--", "--ignored", "--exact", "eval", "--nocapture"])
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .process_group(0)
            .spawn()
            .expect("run cargo test");
        let started = Instant::now();
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return Some(status.success());
            }
            if started.elapsed() > limit {
                // The test, its `spock` children and cargo share the process group.
                let _ = Command::new("kill")
                    .args(["-KILL", &format!("-{}", child.id())])
                    .status();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

fn read_jsonl(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

const FAMILIES: [&str; 4] = ["actions", "guards", "writes", "conditions"];

fn measure(p: Protocol, roots: &Roots, seeds: u64, walks: u32, threads: usize) -> ExitCode {
    let root = p.root(roots);
    let scratch = Scratch::new(p, &root, "measure");
    scratch.apply(None).unwrap();
    if let Err(log) = scratch.build(p.driver()) {
        eprintln!("the clean implementation doesn't build:\n{log}");
        return ExitCode::FAILURE;
    }
    let out = eval_dir()
        .join("measure")
        .join(format!("{}.jsonl", p.measured_as().name()));
    let witnesses = eval_dir().join("witnesses").join(p.measured_as().name());
    let _ = std::fs::remove_file(&out);
    let _ = std::fs::remove_dir_all(&witnesses);
    scratch.write_plan(&json!({
        "mode": "measure",
        "out": out,
        "witnesses": witnesses,
        "families": FAMILIES,
        "seeds": (0..seeds).collect::<Vec<_>>(),
        "walks": walks,
        "steps": STEPS,
        "measure_threads": threads,
    }));
    let ok = scratch.run(p.driver(), Duration::from_secs(6 * 3600));
    let records = read_jsonl(&out);
    let alarms: Vec<&Value> = records
        .iter()
        .filter(|r| {
            (matches!(r["kind"].as_str(), Some("witness" | "walk"))
                && r["result"]["outcome"] != "pass")
                || (r["kind"] == "family" && !r["error"].is_null())
        })
        .collect();
    for a in &alarms {
        eprintln!("false alarm or error on the clean implementation: {a}");
    }
    let budget = Budget::of(&records);
    println!(
        "{}: one walk {:.1}s; extra walks per seed: {:?}",
        p.name(),
        budget.walk,
        budget.extra
    );
    if ok != Some(true) || !alarms.is_empty() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// What each family costs, in default-tier walks (eval/RULE.md, "Budget").
#[derive(Debug, Default)]
struct Budget {
    /// Mean seconds of one default walk on the clean implementation.
    walk: f64,
    /// Seconds per family: generation plus replay.
    family: BTreeMap<String, f64>,
    /// Seconds per write operator: the whole writes generation plus its witnesses' replay.
    operator: BTreeMap<String, f64>,
    extra: BTreeMap<String, u32>,
}

impl Budget {
    fn of(measure: &[Value]) -> Budget {
        let walks: Vec<f64> = measure
            .iter()
            .filter(|r| r["kind"] == "walk")
            .filter_map(|r| r["seconds"].as_f64())
            .collect();
        let walk = walks.iter().sum::<f64>() / walks.len().max(1) as f64;
        let mut b = Budget {
            walk,
            ..Budget::default()
        };
        let mut writes_gen = 0.0;
        for r in measure {
            let fam = r["family"].as_str().unwrap_or_default().to_string();
            match r["kind"].as_str() {
                Some("family") => {
                    let g = r["gen_seconds"].as_f64().unwrap_or(0.0);
                    *b.family.entry(fam.clone()).or_default() += g;
                    if fam == "writes" {
                        writes_gen = g;
                    }
                }
                Some("family_done") => {
                    *b.family.entry(fam).or_default() += r["seconds"].as_f64().unwrap_or(0.0)
                }
                Some("witness") if fam == "writes" => {
                    let group = r["group"].as_str().unwrap_or_default().to_string();
                    *b.operator.entry(group).or_default() += r["seconds"].as_f64().unwrap_or(0.0);
                }
                _ => {}
            }
        }
        for v in b.operator.values_mut() {
            *v += writes_gen;
        }
        let walks_for = |s: f64| {
            if walk > 0.0 {
                (s / walk).ceil() as u32
            } else {
                0
            }
        };
        for (k, s) in b.family.iter().chain(b.operator.iter()) {
            b.extra.insert(k.clone(), walks_for(*s));
        }
        b
    }
}

fn run(
    p: Protocol,
    roots: &Roots,
    set: Set,
    shard: Option<(usize, usize)>,
    only: &[String],
    resume: bool,
) -> ExitCode {
    let root = p.root(roots);
    if set == Set::Seeded && !set_path(p, set).exists() {
        eprintln!("{} has no hand-seeded mutants", p.name());
        return ExitCode::SUCCESS;
    }
    let frozen: MutantSet = read_json(&set_path(p, set));
    let measure_path = eval_dir()
        .join("measure")
        .join(format!("{}.jsonl", p.measured_as().name()));
    let measured = read_jsonl(&measure_path);
    if measured.is_empty() {
        eprintln!(
            "no {}; run `cargo xtask eval measure {}` first",
            measure_path.display(),
            p.name()
        );
        return ExitCode::FAILURE;
    }
    let budget = Budget::of(&measured);
    let seeds: Vec<u64> = measured
        .iter()
        .filter(|r| r["kind"] == "walk")
        .filter_map(|r| r["seed"].as_u64())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let walks = measured
        .iter()
        .filter(|r| r["kind"] == "walk")
        .filter_map(|r| r["index"].as_u64())
        .max()
        .map_or(0, |m| m as u32 + 1);
    let families: Vec<(&str, u32)> = FAMILIES
        .iter()
        .map(|f| (*f, budget.extra.get(*f).copied().unwrap_or(0)))
        .collect();
    let replay_seconds: f64 = measured
        .iter()
        .filter(|r| r["kind"] == "family_done")
        .filter_map(|r| r["seconds"].as_f64())
        .sum();
    let most_extra = families.iter().map(|(_, n)| *n).max().unwrap_or(0);
    let clean = replay_seconds + seeds.len() as f64 * f64::from(walks + most_extra) * budget.walk;
    let limit = Duration::from_secs_f64(clean * TIMEOUT_FACTOR) + TIMEOUT_SLACK;
    let runs = eval_dir().join("runs").join(p.name());
    std::fs::create_dir_all(&runs).unwrap();
    let scratch = Scratch::new(
        p,
        &root,
        &shard.map_or("all".into(), |(k, n)| format!("{k}of{n}")),
    );
    let mine: Vec<&FrozenMutant> = frozen
        .mutants
        .iter()
        .enumerate()
        .filter(|(i, _)| shard.is_none_or(|(k, n)| i % n == k - 1))
        .map(|(_, m)| m)
        .filter(|m| only.is_empty() || only.contains(&m.id))
        .collect();
    eprintln!(
        "{}: {} mutants, time limit {:.0}s each",
        p.name(),
        mine.len(),
        limit.as_secs_f64()
    );
    for m in mine {
        let out = runs.join(format!("{}.jsonl", m.id));
        if resume && read_jsonl(&out).iter().any(|r| r["kind"] == "end") {
            continue;
        }
        let _ = std::fs::remove_file(&out);
        let end = |status: &str, detail: Value| {
            let mut sink = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&out)
                .unwrap();
            use std::io::Write;
            writeln!(
                sink,
                "{}",
                json!({"kind": "end", "id": m.id, "status": status, "detail": detail})
            )
            .unwrap();
        };
        if !m.viable {
            end("unviable", json!("cargo-mutants --check"));
            continue;
        }
        if let Err(e) = scratch.apply(Some(m)) {
            end("unapplied", json!(e));
            continue;
        }
        if let Err(log) = scratch.build(p.driver()) {
            end("unviable", json!(log));
            continue;
        }
        scratch.write_plan(&json!({
            "mode": "mutant",
            "out": out,
            "witnesses": eval_dir().join("witnesses").join(p.measured_as().name()),
            "families": FAMILIES,
            "seeds": seeds,
            "walks": walks,
            "extra": families,
            "steps": STEPS,
        }));
        let started = Instant::now();
        let status = match scratch.run(p.driver(), limit) {
            None => "timeout",
            Some(true) => "finished",
            // The test itself failed: a panic outside a replay (starting the implementation
            // from the model's initial state, say). The records say how far it got.
            Some(false) => "crashed",
        };
        eprintln!(
            "{} {status} in {:.0}s: {}",
            m.id,
            started.elapsed().as_secs_f64(),
            m.name
        );
        end(status, json!({"seconds": started.elapsed().as_secs_f64()}));
    }
    scratch.apply(None).unwrap();
    ExitCode::SUCCESS
}

/// What one mutant's run says, folded.
#[derive(Debug, Default)]
struct Folded {
    status: String,
    /// Groups (families, and `writes:OP`) any of whose witnesses killed it.
    killed_by: BTreeSet<String>,
    /// Per seed, the index of its first killing walk, or `None` if none killed within the
    /// walks it ran.
    first_kill: BTreeMap<u64, Option<u32>>,
    /// Per seed, how many walks it ran.
    walked: BTreeMap<u64, u32>,
    /// A walk ended in an error, not a verdict: the default's result is unknown.
    walk_error: bool,
    /// Seeds whose plain walks (no probes, not strict) killed it.
    plain_kills: BTreeSet<u64>,
}

fn fold(records: &[Value]) -> Folded {
    let mut f = Folded::default();
    for r in records {
        match r["kind"].as_str() {
            Some("witness") => {
                let outcome = r["result"]["outcome"].as_str().unwrap_or_default();
                if matches!(outcome, "fail" | "panic") {
                    let group = r["group"].as_str().unwrap_or_default().to_string();
                    f.killed_by
                        .insert(r["family"].as_str().unwrap_or_default().to_string());
                    f.killed_by.insert(group);
                }
            }
            Some("walk") => {
                let seed = r["seed"].as_u64().unwrap_or_default();
                let k = r["index"].as_u64().unwrap_or_default() as u32;
                let outcome = r["result"]["outcome"].as_str().unwrap_or_default();
                *f.walked.entry(seed).or_default() = k + 1;
                let first = f.first_kill.entry(seed).or_default();
                if matches!(outcome, "fail" | "panic") && first.is_none() {
                    *first = Some(k);
                }
                if outcome == "error" {
                    f.walk_error = true;
                }
            }
            Some("plain_walk") => {
                if matches!(r["result"]["outcome"].as_str(), Some("fail" | "panic")) {
                    f.plain_kills.insert(r["seed"].as_u64().unwrap_or_default());
                }
            }
            Some("end") => f.status = r["status"].as_str().unwrap_or_default().to_string(),
            _ => {}
        }
    }
    f
}

impl Folded {
    /// Whether the default kills at `budget` walks per seed: `Some(true)` if a seed kills
    /// within it, `Some(false)` if every seed ran that far without, `None` if unknown.
    fn default_kills(&self, seeds: &[u64], budget: u32) -> Option<bool> {
        if seeds
            .iter()
            .any(|s| matches!(self.first_kill.get(s), Some(Some(k)) if *k < budget))
        {
            return Some(true);
        }
        if self.walk_error {
            return None;
        }
        let all_ran = seeds
            .iter()
            .all(|s| self.walked.get(s).copied().unwrap_or(0) >= budget);
        all_ran.then_some(false)
    }
}

#[derive(Debug, Deserialize)]
struct Triage {
    /// `real`: a behavioural bug a user of the implementation could observe.
    /// `not_behavioural`: the kill is an artefact (the harness, the driver, a panic in code
    /// only the test reaches).
    verdict: String,
    note: String,
}

fn report() -> ExitCode {
    let triage: BTreeMap<String, Triage> = {
        let path = eval_dir().join("triage.json");
        if path.exists() {
            read_json(&path)
        } else {
            BTreeMap::new()
        }
    };
    let mut md = String::new();
    writeln!(md, "# Evidence program, run 3b\n").unwrap();
    writeln!(
        md,
        "Generated by `cargo xtask eval report` from `eval/`; the rule is `eval/RULE.md`.\n"
    )
    .unwrap();
    // counted[group][protocol] = triaged real kills the default misses at the group's budget.
    let mut counted: BTreeMap<String, BTreeMap<Protocol, Vec<String>>> = BTreeMap::new();
    let mut pending: Vec<String> = vec![];
    let mut sufficient: BTreeMap<Protocol, bool> = BTreeMap::new();
    let (mut pool_mutants, mut pool_targets) = (0, 0);
    for p in Protocol::ALL {
        let path = set_path(p, Set::Machine);
        if !path.exists() {
            continue;
        }
        let set: MutantSet = read_json(&path);
        let measured = read_jsonl(
            &eval_dir()
                .join("measure")
                .join(format!("{}.jsonl", p.measured_as().name())),
        );
        let budget = Budget::of(&measured);
        let seeds: Vec<u64> = measured
            .iter()
            .filter(|r| r["kind"] == "walk")
            .filter_map(|r| r["seed"].as_u64())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let base = measured
            .iter()
            .filter(|r| r["kind"] == "walk")
            .filter_map(|r| r["index"].as_u64())
            .max()
            .map_or(0, |m| m as u32 + 1);
        let viable = set.mutants.iter().filter(|m| m.viable).count();
        sufficient.insert(p, p.pooled());
        if p.pooled() {
            pool_mutants += viable;
            pool_targets += 1;
        }
        if seeds.len() as u64 != SEEDS || base != WALKS {
            writeln!(md, "**{}: measured with {} seeds x {base} walks, not the pre-registered {SEEDS} x {WALKS}; nothing below counts.**\n", p.name(), seeds.len()).unwrap();
            sufficient.insert(p, false);
        }
        writeln!(md, "## {}\n", p.name()).unwrap();
        writeln!(
            md,
            "{} mutants from {} at {}, {viable} compile; {} tier, {}. Default: {} seeds x {base} walks of up to {STEPS} steps, strict, every input probed in every state; one walk {:.1}s.\n",
            set.mutants.len(),
            set.tool,
            &set.source_commit[..set.source_commit.len().min(7)],
            p.tier(),
            if p.pooled() { "pooled" } else { "confirmation only" },
            seeds.len(),
            budget.walk
        )
        .unwrap();
        writeln!(
            md,
            "| group | seconds | extra walks per seed |\n|---|---|---|"
        )
        .unwrap();
        for (g, s) in budget.family.iter().chain(budget.operator.iter()) {
            writeln!(md, "| {g} | {s:.1} | {} |", budget.extra[g]).unwrap();
        }
        writeln!(md).unwrap();
        let mut statuses: BTreeMap<String, usize> = BTreeMap::new();
        let mut default_base = 0;
        let mut plain = 0;
        let mut rows = vec![];
        for m in &set.mutants {
            let f = fold(&read_jsonl(
                &eval_dir()
                    .join("runs")
                    .join(p.name())
                    .join(format!("{}.jsonl", m.id)),
            ));
            let status = if f.status.is_empty() {
                "not run".to_string()
            } else {
                f.status.clone()
            };
            *statuses.entry(status.clone()).or_default() += 1;
            if f.default_kills(&seeds, base) == Some(true) {
                default_base += 1;
            }
            if !f.plain_kills.is_empty() {
                plain += 1;
            }
            let mut beyond = vec![];
            for g in &f.killed_by {
                let Some(extra) = budget.extra.get(g) else {
                    continue;
                };
                if f.status == "finished" && f.default_kills(&seeds, base + extra) == Some(false) {
                    beyond.push(g.clone());
                    match triage.get(&m.id) {
                        Some(t) if t.verdict == "real" => counted
                            .entry(g.clone())
                            .or_default()
                            .entry(p)
                            .or_default()
                            .push(m.id.clone()),
                        Some(_) => {}
                        None => pending.push(m.id.clone()),
                    }
                }
            }
            let seeds_killing = seeds
                .iter()
                .filter(|s| matches!(f.first_kill.get(s), Some(Some(k)) if *k < base))
                .count();
            rows.push(format!(
                "| {} | {} | {status} | {seeds_killing}/{} | {} | {} | {} |",
                m.id,
                m.name.replace('|', "\\|"),
                seeds.len(),
                f.killed_by
                    .iter()
                    .filter(|g| FAMILIES.contains(&g.as_str()))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
                beyond.join(", "),
                triage
                    .get(&m.id)
                    .map_or(String::new(), |t| format!("{}: {}", t.verdict, t.note)),
            ));
        }
        writeln!(md, "Runs: {statuses:?}. The default kills {default_base} at its base budget; the walks tier (no probes, not strict) kills {plain}.\n").unwrap();
        writeln!(md, "| id | mutant | run | seeds killing (base) | families killing | killed beyond the default's budget | triage |\n|---|---|---|---|---|---|---|").unwrap();
        for r in rows {
            writeln!(md, "{r}").unwrap();
        }
        writeln!(md).unwrap();
    }
    for p in Protocol::ALL {
        let path = set_path(p, Set::Seeded);
        if !path.exists() {
            continue;
        }
        let set: MutantSet = read_json(&path);
        writeln!(
            md,
            "## {} hand-seeded mutants (reported, never counted)\n",
            p.name()
        )
        .unwrap();
        writeln!(md, "| id | run | default seeds killing | walks tier | families killing |\n|---|---|---|---|---|").unwrap();
        for m in &set.mutants {
            let f = fold(&read_jsonl(
                &eval_dir()
                    .join("runs")
                    .join(p.name())
                    .join(format!("{}.jsonl", m.id)),
            ));
            let killing = f.first_kill.values().filter(|k| k.is_some()).count();
            writeln!(
                md,
                "| {} | {} | {killing} | {} | {} |",
                m.id,
                if f.status.is_empty() {
                    "not run"
                } else {
                    &f.status
                },
                f.plain_kills.len(),
                f.killed_by.iter().cloned().collect::<Vec<_>>().join(", ")
            )
            .unwrap();
        }
        writeln!(md).unwrap();
    }
    pending.sort();
    pending.dedup();
    writeln!(md, "## Shortlist (the rule)\n").unwrap();
    let pool_ok = pool_mutants >= MIN_MUTANTS && pool_targets >= MIN_TARGETS;
    writeln!(
        md,
        "Pool: {pool_mutants} compiling mutants over {pool_targets} targets ({}).\n",
        if pool_ok {
            "sufficient"
        } else {
            "**insufficient: nothing is shortlisted**"
        }
    )
    .unwrap();
    writeln!(
        md,
        "| family or operator | counted kills per target | small / medium / large | confirmation (Multi-Paxos, Raft) | verdict |\n|---|---|---|---|---|"
    )
    .unwrap();
    let mut groups: BTreeSet<String> = FAMILIES.iter().map(|s| s.to_string()).collect();
    groups.extend(counted.keys().cloned());
    for g in groups {
        let per = counted.get(&g).cloned().unwrap_or_default();
        let pooled: Vec<(&Protocol, &Vec<String>)> = per
            .iter()
            .filter(|(p, ks)| sufficient.get(p) == Some(&true) && !ks.is_empty())
            .collect();
        let total: usize = pooled.iter().map(|(_, ks)| ks.len()).sum();
        let most = pooled.iter().map(|(_, ks)| ks.len()).max().unwrap_or(0);
        let shortlisted = pool_ok
            && if g.starts_with("writes:") {
                total >= OPERATOR_KILLS && pooled.len() >= OPERATOR_TARGETS
            } else {
                total >= FAMILY_KILLS && pooled.len() >= FAMILY_TARGETS && 2 * most <= total
            };
        let by_tier = |tier: &str| -> usize {
            pooled
                .iter()
                .filter(|(p, _)| p.tier() == tier)
                .map(|(_, ks)| ks.len())
                .sum()
        };
        let cells: Vec<String> = pooled
            .iter()
            .map(|(p, ks)| format!("{} {}", p.name(), ks.len()))
            .collect();
        let confirm: Vec<String> = per
            .iter()
            .filter(|(p, _)| !p.pooled())
            .map(|(p, ks)| format!("{} {}", p.name(), ks.len()))
            .collect();
        writeln!(
            md,
            "| {g} | {} | {} / {} / {} | {} | {} |",
            cells.join(", "),
            by_tier("small"),
            by_tier("medium"),
            by_tier("large"),
            confirm.join(", "),
            if shortlisted {
                "shortlisted: stays"
            } else {
                "not shortlisted: cut proposed"
            }
        )
        .unwrap();
    }
    if !pending.is_empty() {
        writeln!(
            md,
            "\nAwaiting triage (not counted): {}.",
            pending.join(", ")
        )
        .unwrap();
    }
    std::fs::write(eval_dir().join("report.md"), &md).unwrap();
    print!("{md}");
    ExitCode::SUCCESS
}

pub fn main() -> ExitCode {
    let cli = Cli::parse_from(std::env::args().skip(1));
    match cli.cmd {
        Cmd::Freeze { protocol, roots } => freeze(protocol, &roots),
        Cmd::Measure {
            protocol,
            roots,
            seeds,
            walks,
            threads,
        } => measure(protocol, &roots, seeds, walks, threads),
        Cmd::Run {
            protocol,
            roots,
            set,
            shard,
            mutants,
            resume,
        } => run(protocol, &roots, set, shard, &mutants, resume),
        Cmd::Report => report(),
    }
}
