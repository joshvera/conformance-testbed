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
/// Run 3c (eval/RULE.md v4): the long uniform arm's steps (S60's most). W60's weights come
/// from eval/reach.py.
pub const LONG_STEPS: u32 = 300;
/// The pool must hold this many compiling mutants over at least `MIN_TARGETS` targets.
pub const MIN_MUTANTS: usize = 200;
pub const MIN_TARGETS: usize = 8;
/// The wrong-model arm must hold this many wrong models over at least `MIN_SPEC_TARGETS`.
pub const MIN_SPEC_MUTANTS: usize = 100;
pub const MIN_SPEC_TARGETS: usize = 5;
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
/// Caps the per-mutant time limit at this many seconds when set, so a CI job's wall time is
/// bounded by its runner's timeout rather than by the slowest mutant's measured cost.
pub const MUTANT_TIMEOUT_ENV: &str = "EVAL_MUTANT_TIMEOUT";

/// `limit`, capped by `EVAL_MUTANT_TIMEOUT` (seconds) when that is set to a number.
fn mutant_limit(limit: Duration) -> Duration {
    std::env::var(MUTANT_TIMEOUT_ENV)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(limit, |cap| limit.min(Duration::from_secs(cap)))
}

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
        /// The default arm (run 3c); d60 also generates and times the families.
        #[arg(long, value_enum, default_value_t = Arm::D60)]
        arm: Arm,
        /// The first seed measured (run 3c: 1000, so no eval seed is a measure seed).
        #[arg(long, default_value_t = 0)]
        first_seed: u64,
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
        /// The default arm (run 3c). d300 and w60 replay no families: a mutant walks the base
        /// budget plus the most extra walks, in this arm, of any group that killed it in d60.
        #[arg(long, value_enum, default_value_t = Arm::D60)]
        arm: Arm,
        /// Walk the base budget only, with no families (3c's contested test, and A and B's
        /// runs at equal time).
        #[arg(long)]
        base_only: bool,
        /// The seeds, as FIRST..LAST inclusive (run 3c: 0..9 base, 10..49 for A and B), instead
        /// of the measure's.
        #[arg(long, value_parser = parse_seeds)]
        seeds: Option<(u64, u64)>,
        /// Replay only these families and their corpora (eval/RULE.md item 18, stage 3); all
        /// four by default, as in 3c.
        #[arg(long = "family", value_parser = ["actions", "guards", "writes", "conditions"])]
        families: Vec<String>,
    },
    /// List and freeze a protocol's assignment deletions (eval/RULE.md v4, item 3), each
    /// checked to compile.
    DelFreeze {
        protocol: Protocol,
        #[command(flatten)]
        roots: Roots,
    },
    /// List and freeze the spec mutants of a protocol (the wrong-model arm), classifying each
    /// by `spock check`: unviable, self-caught, equivalent, or a wrong model.
    SpecFreeze {
        protocol: Protocol,
        #[command(flatten)]
        roots: Roots,
    },
    /// Time each frozen family's and each saved corpus's replay on the clean implementation,
    /// `repeat` times (run 3c's replay times, eval/RULE.md v4, item 14), into
    /// eval/measure/T-replay.jsonl.
    ReplayTime {
        protocol: Protocol,
        #[command(flatten)]
        roots: Roots,
        #[arg(long, default_value_t = 5)]
        repeat: u32,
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
    /// Paxos on its `one_acceptor` model (run 3c: every model the spec declares).
    Paxos1,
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
    /// Proposed for a later round (eval/targets/README.md); not in 3c's frozen rule.
    Lsm,
    /// Proposed for a later round (eval/targets/README.md); not in 3c's frozen rule.
    Locks,
    /// Step 0's guards design, main implementation (eval/targets/README.md); not in 3c.
    Hints,
    /// The same spec's control implementation, written from the spec alone; not in 3c.
    HintsControl,
    /// Hinted handoff's third implementation, from the spec and API alone: the 3c addendum's
    /// candidate (eval/targets/candidates.md).
    HintsV3,
    /// A 3c addendum candidate for writes (eval/targets/candidates.md).
    Sweep,
    /// A 3c addendum candidate for writes (eval/targets/candidates.md).
    Defrag,
    /// A 3c addendum candidate for guards (eval/targets/candidates.md).
    Ckpt,
    /// A 3c addendum candidate (model `deep`; eval/targets/candidates.md).
    Admit,
    /// A 3c addendum candidate for guards (eval/targets/candidates.md).
    Placement,
    /// raft-rs (`vendor/raft-rs`), mutated in `raft.rs`; not in 3c.
    RaftRs,
    /// raft-rs again, mutated where the application meets `RawNode` (the Ready protocol)
    /// and `MemStorage`: `raw_node.rs`, `raft_log.rs`, `storage.rs`. A case study (F0014),
    /// not in 3c.
    RaftRsReady,
}

impl Protocol {
    /// Whether the target is in the pool that decides (Multi-Paxos and Raft only confirm).
    pub fn pooled(self) -> bool {
        !matches!(
            self,
            Protocol::Multipaxos
                | Protocol::Raft
                | Protocol::Lsm
                | Protocol::Locks
                | Protocol::Hints
                | Protocol::HintsControl
                | Protocol::HintsV3
                | Protocol::Sweep
                | Protocol::Defrag
                | Protocol::Ckpt
                | Protocol::Admit
                | Protocol::Placement
                | Protocol::RaftRs
                | Protocol::RaftRsReady
        )
    }

    /// The tier the report groups counted kills by, from the cover model's state count.
    pub fn tier(self) -> &'static str {
        match self {
            Protocol::Paxos | Protocol::Paxos1 => "medium",
            Protocol::Inbox
            | Protocol::Kvs
            | Protocol::Multipaxos
            | Protocol::Raft
            | Protocol::RaftRs
            | Protocol::RaftRsReady => "large",
            _ => "small",
        }
    }

    pub const ALL: [Protocol; 24] = [
        Protocol::Paxos,
        Protocol::Paxos1,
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
        Protocol::Lsm,
        Protocol::Locks,
        Protocol::Hints,
        Protocol::HintsControl,
        Protocol::HintsV3,
        Protocol::Sweep,
        Protocol::Defrag,
        Protocol::Ckpt,
        Protocol::Admit,
        Protocol::Placement,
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
    /// Spec mutants (`spec-freeze`), the wrong-model arm: the implementation stays clean and
    /// every family is generated from the mutated spec.
    Spec,
    /// Hand-made wrong models: reported, never counted.
    SpecSeeded,
    /// Assignment deletions (`del-freeze`, run 3c): implementation mutants, reported with and
    /// without them.
    Del,
}

impl Set {
    fn of_spec(self) -> bool {
        matches!(self, Set::Spec | Set::SpecSeeded)
    }
}

impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Protocol::Paxos => "paxos",
            Protocol::Paxos1 => "paxos1",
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
            Protocol::Lsm => "lsm",
            Protocol::Locks => "locks",
            Protocol::Hints => "hints",
            Protocol::HintsControl => "hints_control",
            Protocol::HintsV3 => "hints_v3",
            Protocol::Sweep => "sweep",
            Protocol::Defrag => "defrag",
            Protocol::Ckpt => "ckpt",
            Protocol::Admit => "admit",
            Protocol::Placement => "placement",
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
            Protocol::Paxos | Protocol::Paxos1 => (&["crates/consensus/src/paxos.rs"], "consensus"),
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
            Protocol::Lsm => (&["crates/consensus/src/lsm.rs"], "consensus"),
            Protocol::Locks => (&["crates/consensus/src/locks.rs"], "consensus"),
            Protocol::Hints => (&["crates/consensus/src/hints.rs"], "consensus"),
            Protocol::HintsControl => (&["crates/consensus/src/hints_control.rs"], "consensus"),
            Protocol::HintsV3 => (&["crates/consensus/src/hints_v3.rs"], "consensus"),
            Protocol::Sweep => (&["crates/consensus/src/sweep.rs"], "consensus"),
            Protocol::Defrag => (&["crates/consensus/src/defrag.rs"], "consensus"),
            Protocol::Ckpt => (&["crates/consensus/src/ckpt.rs"], "consensus"),
            Protocol::Admit => (&["crates/consensus/src/admit.rs"], "consensus"),
            Protocol::Placement => (&["crates/consensus/src/placement.rs"], "consensus"),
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

    /// The spec file the wrong-model arm mutates, its cover model and its walk model (as the
    /// target's `tests/eval.rs` names them).
    fn spec(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Protocol::Paxos => (
                "specs/paxos/paxos.spock",
                "three_acceptors",
                "three_ballots",
            ),
            Protocol::Paxos1 => (
                "specs/paxos/paxos.spock",
                "one_acceptor_walk",
                "one_acceptor_walk",
            ),
            Protocol::Multipaxos => ("specs/multipaxos/multipaxos.spock", "small", "small"),
            Protocol::Raft => ("specs/raft_vote.spock", "three", "three"),
            Protocol::Ring => ("specs/ring/ring.spock", "small", "small"),
            Protocol::Circbuf => ("specs/circbuf/circbuf.spock", "small", "small"),
            Protocol::Inbox => ("specs/inbox/inbox.spock", "small", "small"),
            Protocol::Memref => ("specs/memref/memref.spock", "small", "small"),
            Protocol::Unrelated => ("specs/unrelated/unrelated.spock", "small", "small"),
            Protocol::Abp => ("specs/abp/abp.spock", "small", "small"),
            Protocol::TwoPhase => ("specs/two_phase/two_phase.spock", "three_rms", "three_rms"),
            Protocol::Kvs => ("specs/kvs/kvs.spock", "small", "small"),
            Protocol::Lsm => ("specs/lsm/lsm.spock", "small", "small"),
            Protocol::Locks => ("specs/locks/locks.spock", "small", "small"),
            Protocol::Hints | Protocol::HintsControl | Protocol::HintsV3 => {
                ("specs/hints/hints.spock", "small", "small")
            }
            Protocol::Sweep => ("specs/sweep/sweep.spock", "small", "small"),
            Protocol::Defrag => ("specs/defrag/defrag.spock", "small", "small"),
            Protocol::Ckpt => ("specs/ckpt/ckpt.spock", "small", "small"),
            Protocol::Admit => ("specs/admit/admit.spock", "deep", "deep"),
            Protocol::Placement => ("specs/placement/placement.spock", "small", "small"),
            Protocol::RaftRs | Protocol::RaftRsReady => {
                ("specs/raftrs/raftrs.spock", "wide_bounded", "wide")
            }
        }
    }

    /// Plan fields that move the target off the models its `tests/eval.rs` names.
    fn model_overrides(self) -> Value {
        match self {
            Protocol::Paxos1 => {
                json!({"model": "one_acceptor_walk", "walk_model": "one_acceptor_walk"})
            }
            _ => json!({}),
        }
    }

    /// The package whose `tests/eval.rs` runs the eval.
    fn driver(self) -> &'static str {
        match self {
            Protocol::Paxos | Protocol::Paxos1 => "paxos-driver",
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
            Protocol::Lsm => "lsm-driver",
            Protocol::Locks => "locks-driver",
            Protocol::Hints | Protocol::HintsControl | Protocol::HintsV3 => "hints-driver",
            Protocol::Sweep => "sweep-driver",
            Protocol::Defrag => "defrag-driver",
            Protocol::Ckpt => "ckpt-driver",
            Protocol::Admit => "admit-driver",
            Protocol::Placement => "placement-driver",
            Protocol::RaftRs | Protocol::RaftRsReady => "raftrs-driver",
        }
    }

    /// The test target in [`Protocol::driver`]'s package that runs the eval.
    fn eval_test(self) -> &'static str {
        match self {
            Protocol::HintsControl => "eval_control",
            Protocol::HintsV3 => "eval_v3",
            _ => "eval",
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
    /// The bytes `start..end` deleted, which must read `text` (assignment deletion, run 3c).
    Delete {
        start: usize,
        end: usize,
        text: String,
    },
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

/// A default arm of run 3c (eval/RULE.md v4, item 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Arm {
    /// Uniform walks of up to 60 steps: 3b's default, and the arm the families run in.
    D60,
    /// Uniform walks of up to 300 steps.
    D300,
    /// Walks of up to 60 steps weighted by `eval/weights/T.json` (written by eval/reach.py).
    W60,
    /// Swarm walks: each draws its own action mask, weights and length (30 to 300) from its
    /// walk seed. Decides only Spock's default walk (eval/RULE.md v4, item 13).
    S60,
}

impl Arm {
    fn suffix(self) -> &'static str {
        match self {
            Arm::D60 => "",
            Arm::D300 => "-d300",
            Arm::W60 => "-w60",
            Arm::S60 => "-s60",
        }
    }

    fn steps(self) -> u32 {
        match self {
            Arm::D300 | Arm::S60 => LONG_STEPS,
            _ => STEPS,
        }
    }

    /// The arm's walk weights for `p`, or an error when W60's haven't been derived.
    fn weights(self, p: Protocol) -> Result<Vec<(String, u32)>, String> {
        if self != Arm::W60 {
            return Ok(vec![]);
        }
        let path = weights_path(p);
        if !path.exists() {
            return Err(format!(
                "no {}; run `python3 eval/reach.py {}` first",
                path.display(),
                p.name()
            ));
        }
        let w: BTreeMap<String, u32> = read_json(&path);
        Ok(w.into_iter().collect())
    }
}

fn weights_path(p: Protocol) -> PathBuf {
    eval_dir()
        .join("weights")
        .join(format!("{}.json", p.name()))
}

/// Where `p`'s clean measurement for `arm` is: [`Protocol::measured_as`]'s.
fn measure_path(p: Protocol, arm: Arm) -> PathBuf {
    eval_dir()
        .join("measure")
        .join(format!("{}{}.jsonl", p.measured_as().name(), arm.suffix()))
}

/// Run 3c's saved corpora R (eval/RULE.md v4, item 14), written by eval/corpus3c.py.
fn corpus_path(p: Protocol) -> PathBuf {
    eval_dir().join("corpus").join(format!("{}.json", p.name()))
}

/// The corpora a run replays: the clean spec's (`default`), or for a spec mutant the ones
/// built from its wrong model (`by_mutant`; none when it has no entry). Each carries the file's
/// steps and weights (W\*'s).
fn corpora(p: Protocol, mutant: Option<&str>, families: &[&str]) -> Vec<Value> {
    let path = corpus_path(p);
    if !path.exists() {
        return vec![];
    }
    let file: Value = read_json(&path);
    let list = match mutant {
        None => &file["default"],
        Some(id) => &file["by_mutant"][id],
    };
    let weights: Vec<(String, u64)> = file["weights"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(a, n)| (a.clone(), n.as_u64().unwrap_or(1)))
        .collect();
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["family"].as_str().is_none_or(|f| families.contains(&f)))
        .map(|c| {
            json!({
                "name": c["name"],
                "walks": c["walks"],
                "steps": file["steps"],
                "weights": weights,
            })
        })
        .collect()
}

fn runs_dir(p: Protocol, arm: Arm, base_only: bool, seeds: Option<(u64, u64)>) -> PathBuf {
    eval_dir().join("runs").join(format!(
        "{}{}{}{}",
        p.name(),
        arm.suffix(),
        if base_only { "-base" } else { "" },
        seeds.map_or(String::new(), |(a, b)| format!("-seeds{a}-{b}"))
    ))
}

fn parse_seeds(s: &str) -> Result<(u64, u64), String> {
    let (a, b) = s.split_once("..").ok_or("seeds are FIRST..LAST")?;
    let (a, b): (u64, u64) = (
        a.parse().map_err(|_| format!("{a} is not a seed"))?,
        b.parse().map_err(|_| format!("{b} is not a seed"))?,
    );
    if a > b {
        return Err(format!("{a} is after {b}"));
    }
    Ok((a, b))
}

/// The walk model's actions in declaration order (as `spock check --cover actions` lists
/// them), for S60's per-walk draws.
fn swarm_actions(p: Protocol, roots: &Roots) -> Result<Vec<String>, String> {
    let (spec, _, walk) = p.spec();
    let walk = p.model_overrides()["walk_model"]
        .as_str()
        .unwrap_or(walk)
        .to_string();
    let out = std::process::Command::new(spock_bin())
        .args(["check", "--json", "--model", &walk, "--cover", "actions"])
        .arg(p.root(roots).join(spec))
        .output()
        .map_err(|e| format!("running spock: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("spock check: {e}"))?;
    let actions: Vec<String> = v["coverage"]["actions"]
        .as_array()
        .ok_or("no actions coverage")?
        .iter()
        .filter_map(|a| a["action"].as_str().map(String::from))
        .collect();
    if actions.is_empty() {
        return Err("no actions".into());
    }
    Ok(actions)
}

/// Walks per seed in `arm` at equal time (eval/RULE.md v4, item 4): T = 10 × t_walk(D60), and
/// the arm walks max(1, floor(T / t_walk(arm))), at most the harness's 999.
fn equal_time_walks(t_d60: f64, t_arm: f64) -> u32 {
    if t_arm <= 0.0 {
        return WALKS;
    }
    ((f64::from(WALKS) * t_d60 / t_arm).floor() as u32).clamp(1, 999)
}

/// The groups (families and write operators) whose witnesses failed in a run's records.
fn killing_groups(records: &[Value]) -> BTreeSet<String> {
    let mut groups = BTreeSet::new();
    for r in records.iter().filter(|r| r["kind"] == "witness") {
        if r["result"]["outcome"] != "pass" {
            if let Some(g) = r["group"].as_str() {
                groups.insert(g.to_string());
            }
            if let Some(f) = r["family"].as_str() {
                groups.insert(f.to_string());
            }
        }
    }
    groups
}

fn set_path(p: Protocol, set: Set) -> PathBuf {
    // Paxos on another model runs Paxos's frozen mutants.
    let name = match p {
        Protocol::Paxos1 => "paxos",
        _ => p.name(),
    };
    eval_dir().join("mutants").join(match set {
        Set::Machine => format!("{name}.json"),
        Set::Seeded => format!("{name}-seeded.json"),
        Set::Spec => format!("{name}-spec.json"),
        Set::SpecSeeded => format!("{name}-spec-seeded.json"),
        Set::Del => format!("{name}-del.json"),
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
        Protocol::Paxos | Protocol::Paxos1 => crate::PAXOS_MUTANTS,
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
        | Protocol::Lsm
        | Protocol::Locks
        | Protocol::Hints
        | Protocol::HintsControl
        | Protocol::HintsV3
        | Protocol::Sweep
        | Protocol::Defrag
        | Protocol::Ckpt
        | Protocol::Admit
        | Protocol::Placement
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

/// The `spock` binary the eval runs: `$SPOCK_BIN` (as the harness reads it), or `spock`.
fn spock_bin() -> PathBuf {
    std::env::var_os("SPOCK_BIN").map_or_else(|| "spock".into(), PathBuf::from)
}

/// What `spock check --json` says of one model of a spec: `Ok((distinct, generated))` when it
/// passes, or `Err(kind)`: `"unbounded"` when it passed `max_distinct` states (its state space
/// grew past what a test could be generated from), `"unviable"` when no state was checked (it
/// doesn't load), else `"self-caught"` (an invariant, refinement or evaluation error caught it).
fn check_counts(
    spec: &Path,
    model: &str,
    max_distinct: Option<u64>,
) -> Result<(u64, u64), &'static str> {
    let mut cmd = Command::new(spock_bin());
    cmd.args(["check", "--json", "--no-cache", "--model", model]);
    if let Some(n) = max_distinct {
        cmd.args(["--max-distinct", &n.to_string()]);
    }
    let out = cmd.arg(spec).output().expect("run spock check");
    let Ok(report) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Err("unviable");
    };
    let counts = (
        report["distinct"].as_u64().unwrap_or(0),
        report["generated"].as_u64().unwrap_or(0),
    );
    match report["outcome"]["kind"].as_str() {
        Some("ok") => Ok(counts),
        _ if report["outcome"]["cause"] == "budget" => Err("unbounded"),
        _ if counts == (0, 0) => Err("unviable"),
        _ => Err("self-caught"),
    }
}

/// `del-freeze`: every assignment deletion of the protocol's implementation file, frozen with
/// whether it compiles (in a scratch copy, as `run` builds it).
fn del_freeze(p: Protocol, roots: &Roots) -> ExitCode {
    if p == Protocol::Paxos1 {
        eprintln!("paxos1 runs paxos's deletions: freeze paxos");
        return ExitCode::FAILURE;
    }
    let root = p.root(roots);
    let file = match p.target().0 {
        [file] => *file,
        _ => {
            eprintln!(
                "{} mutates more than one file: del-freeze takes one",
                p.name()
            );
            return ExitCode::FAILURE;
        }
    };
    let text = std::fs::read_to_string(root.join(file)).unwrap();
    let scratch = Scratch::new(p, &root, "del-freeze");
    let mut mutants = Vec::new();
    for (i, d) in crate::delmut::deletions(&text).into_iter().enumerate() {
        let change = Change::Delete {
            start: d.start,
            end: d.end,
            text: d.text,
        };
        let viable = scratch.apply(None, Some(&change)).is_ok() && scratch.build(p).is_ok();
        eprintln!(
            "{}-del-{i:03} {} {}",
            p.name(),
            if viable { "compiles" } else { "unviable" },
            d.name
        );
        mutants.push(FrozenMutant {
            id: format!("{}-del-{i:03}", p.name()),
            name: d.name,
            genre: Some("assignment deletion".into()),
            viable,
            file: None,
            change,
        });
    }
    scratch.apply(None, None).unwrap();
    let viable = mutants.iter().filter(|m| m.viable).count();
    let n = mutants.len();
    write_json(
        &set_path(p, Set::Del),
        &MutantSet {
            protocol: p,
            tool: "cargo xtask eval del-freeze (crates/xtask/src/delmut.rs)".into(),
            source_commit: git_head(&root),
            file: file.to_string(),
            mutants,
        },
    );
    println!("{}: {n} deletions, {viable} compile", p.name());
    ExitCode::SUCCESS
}

fn spec_freeze(p: Protocol, roots: &Roots) -> ExitCode {
    let root = p.root(roots);
    let (file, cover, walk) = p.spec();
    let path = root.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    let models: Vec<&str> = if cover == walk {
        vec![cover]
    } else {
        vec![cover, walk]
    };
    let clean: Vec<(u64, u64)> = models
        .iter()
        .map(|m| check_counts(&path, m, None).unwrap_or_else(|e| panic!("clean {file} {m}: {e}")))
        .collect();
    let candidates = crate::specmut::mutants(&text);
    let dir = std::env::temp_dir().join(format!("eval-spec-{}", p.name()));
    std::fs::create_dir_all(&dir).unwrap();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let kinds = std::sync::Mutex::new(vec![String::new(); candidates.len()]);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(m) = candidates.get(i) else { break };
                    // Same file name as the spec, so its imports and messages read the same.
                    let sub = dir.join(format!("{i:03}"));
                    let at = sub.join(file);
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    // A spec may import siblings (Paxos refines voting.spock): copy them.
                    for sib in std::fs::read_dir(path.parent().unwrap()).unwrap().flatten() {
                        let _ =
                            std::fs::copy(sib.path(), at.parent().unwrap().join(sib.file_name()));
                    }
                    std::fs::write(&at, &m.text).unwrap();
                    // Same counts on every model is not proof of the same graph (a sender
                    // that skips a push its resend makes anyway keeps both), so these run too.
                    let mut kind = "same-counts";
                    for (model, clean) in models.iter().zip(&clean) {
                        // Ten times the clean model's states, at least 10,000.
                        let cap = (clean.0 * 10).max(10_000);
                        match check_counts(&at, model, Some(cap)) {
                            Err(k) => {
                                kind = k;
                                break;
                            }
                            Ok(c) if c != *clean => kind = "wrong",
                            Ok(_) => {}
                        }
                    }
                    let _ = std::fs::remove_dir_all(&sub);
                    kinds.lock().unwrap()[i] = kind.to_string();
                }
            });
        }
    });
    let kinds = kinds.into_inner().unwrap();
    let mutants: Vec<FrozenMutant> = candidates
        .iter()
        .zip(&kinds)
        .enumerate()
        .map(|(i, (m, kind))| FrozenMutant {
            id: format!("{}-spec-{i:03}", p.name()),
            name: m.name.clone(),
            genre: Some(kind.clone()),
            viable: kind == "wrong" || kind == "same-counts",
            file: None,
            change: Change::Diff {
                diff: unified_diff(file, &text, &m.text),
            },
        })
        .collect();
    let mut tally: BTreeMap<&str, usize> = BTreeMap::new();
    for k in &kinds {
        *tally.entry(k.as_str()).or_default() += 1;
    }
    let spock = Command::new(spock_bin())
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    write_json(
        &set_path(p, Set::Spec),
        &MutantSet {
            protocol: p,
            tool: format!("cargo xtask eval spec-freeze ({spock})"),
            source_commit: git_head(&root),
            file: file.to_string(),
            mutants,
        },
    );
    println!("{}: {} spec mutants: {tally:?}", p.name(), candidates.len());
    ExitCode::SUCCESS
}

/// A unified diff from `before` to `after`, both the text of `file`, by `diff -u`.
fn unified_diff(file: &str, before: &str, after: &str) -> String {
    let dir = std::env::temp_dir().join(format!("eval-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::fs::write(&a, before).unwrap();
    std::fs::write(&b, after).unwrap();
    let out = Command::new("diff")
        .args([
            "-u",
            "--label",
            &format!("a/{file}"),
            "--label",
            &format!("b/{file}"),
        ])
        .arg(&a)
        .arg(&b)
        .output()
        .expect("run diff");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A copy of a repository's tracked files, where mutants are applied: the real tree is never
/// written, so a killed run can't leave it mutated.
struct Scratch {
    dir: PathBuf,
    target_dir: PathBuf,
    /// Each file mutants change (in the copy), and its clean text.
    originals: Vec<(PathBuf, String)>,
}

impl Scratch {
    fn new(p: Protocol, root: &Path, slot: &str) -> Scratch {
        Scratch::of(p, root, slot, p.target().0)
    }

    /// A scratch copy whose mutants change `files` (paths relative to `root`).
    fn of(p: Protocol, root: &Path, slot: &str, files: &[&str]) -> Scratch {
        let base = crate::root().join("target/eval");
        let dir = base.join(format!("scratch-{}-{slot}", p.name()));
        let _ = std::fs::remove_dir_all(&dir);
        let listed = Command::new("git")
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
        for f in listed.stdout.split(|b| *b == 0).filter(|f| !f.is_empty()) {
            let rel = Path::new(std::str::from_utf8(f).unwrap());
            let to = dir.join(rel);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(root.join(rel), &to)
                .unwrap_or_else(|e| panic!("copy {}: {e}", rel.display()));
        }
        let originals = files
            .iter()
            .map(|f| {
                let file = dir.join(f);
                let original = std::fs::read_to_string(&file).unwrap();
                (file, original)
            })
            .collect();
        Scratch {
            dir,
            target_dir: base.join(format!("target-{}-{slot}", p.name())),
            originals,
        }
    }

    /// Puts the files back and applies `change` to `file` (a path relative to the repository;
    /// the first file when `None`); an error when it doesn't apply.
    fn apply(&self, file: Option<&str>, change: Option<&Change>) -> Result<(), String> {
        for (f, text) in &self.originals {
            std::fs::write(f, text).unwrap();
        }
        let (file, original) = match file {
            None => &self.originals[0],
            Some(f) => {
                let at = self.dir.join(f);
                self.originals
                    .iter()
                    .find(|(g, _)| *g == at)
                    .ok_or_else(|| format!("{f} is not a file of the set"))?
            }
        };
        match change {
            None => Ok(()),
            Some(Change::Replace { from, to }) => {
                if original.matches(from.as_str()).count() != 1 {
                    return Err(format!("`{from}` must occur once"));
                }
                std::fs::write(file, original.replace(from.as_str(), to)).unwrap();
                Ok(())
            }
            Some(Change::Delete { start, end, text }) => {
                if original.get(*start..*end) != Some(text.as_str()) {
                    return Err(format!("bytes {start}..{end} don't read `{text}`"));
                }
                let mut changed = original.clone();
                changed.replace_range(*start..*end, "");
                std::fs::write(file, changed).unwrap();
                Ok(())
            }
            Some(Change::Diff { diff }) => {
                let mut child = Command::new("patch")
                    .args([
                        "--silent",
                        "--forward",
                        "--no-backup-if-mismatch",
                        "-r",
                        "-",
                    ])
                    .arg(file)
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

    fn cargo(&self, p: Protocol) -> Command {
        let mut cmd = Command::new(env!("CARGO"));
        cmd.args(["test", "--quiet", "-p", p.driver(), "--test", p.eval_test()])
            .current_dir(&self.dir)
            .env("CARGO_TARGET_DIR", &self.target_dir);
        cmd
    }

    fn build(&self, p: Protocol) -> Result<(), String> {
        let out = self
            .cargo(p)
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
    fn run(&self, p: Protocol, limit: Duration) -> Option<bool> {
        use std::os::unix::process::CommandExt;
        let log = std::fs::File::create(self.dir.join("eval.log")).unwrap();
        let mut child = self
            .cargo(p)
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

/// `base` with `extra`'s fields added.
fn merged(mut base: Value, extra: Value) -> Value {
    if let (Some(b), Value::Object(e)) = (base.as_object_mut(), extra) {
        b.extend(e);
    }
    base
}

fn measure(
    p: Protocol,
    roots: &Roots,
    seeds: u64,
    walks: u32,
    threads: usize,
    arm: Arm,
    first_seed: u64,
) -> ExitCode {
    let swarm = if arm == Arm::S60 {
        match swarm_actions(p, roots) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        vec![]
    };
    let weights = match arm.weights(p) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let root = p.root(roots);
    let scratch = Scratch::new(p, &root, "measure");
    scratch.apply(None, None).unwrap();
    if let Err(log) = scratch.build(p) {
        eprintln!("the clean implementation doesn't build:\n{log}");
        return ExitCode::FAILURE;
    }
    let out = measure_path(p, arm);
    let witnesses = eval_dir().join("witnesses").join(p.measured_as().name());
    let _ = std::fs::remove_file(&out);
    // Only d60 generates (and so replaces) the families' witnesses.
    let families: &[&str] = if arm == Arm::D60 { &FAMILIES } else { &[] };
    if arm == Arm::D60 {
        let _ = std::fs::remove_dir_all(&witnesses);
    }
    scratch.write_plan(&merged(
        json!({
            "mode": "measure",
            "out": out,
            "witnesses": witnesses,
            "families": families,
            "seeds": (first_seed..first_seed + seeds).collect::<Vec<_>>(),
            "walks": walks,
            "steps": arm.steps(),
            "weights": weights,
            "swarm": swarm,
            "measure_threads": threads,
        }),
        p.model_overrides(),
    ));
    let ok = scratch.run(p, Duration::from_secs(6 * 3600));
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

fn replay_time(p: Protocol, roots: &Roots, repeat: u32) -> ExitCode {
    let root = p.root(roots);
    let scratch = Scratch::new(p, &root, "replay-time");
    scratch.apply(None, None).unwrap();
    if let Err(log) = scratch.build(p) {
        eprintln!("the clean implementation doesn't build:\n{log}");
        return ExitCode::FAILURE;
    }
    let out = eval_dir()
        .join("measure")
        .join(format!("{}-replay.jsonl", p.name()));
    let _ = std::fs::remove_file(&out);
    scratch.write_plan(&merged(
        json!({
            "mode": "time",
            "out": out,
            "witnesses": eval_dir().join("witnesses").join(p.measured_as().name()),
            "families": FAMILIES,
            "seeds": [],
            "walks": 0,
            "steps": STEPS,
            "corpora": corpora(p, None, &FAMILIES),
            "repeat": repeat,
        }),
        p.model_overrides(),
    ));
    let ok = scratch.run(p, Duration::from_secs(6 * 3600));
    let records = read_jsonl(&out);
    let alarms: Vec<&Value> = records
        .iter()
        .filter(|r| r["killed"] == true || !r["error"].is_null())
        .collect();
    for a in &alarms {
        eprintln!("false alarm or error on the clean implementation: {a}");
    }
    if ok != Some(true) || !alarms.is_empty() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// The median of `xs` (the mean of the middle two when even); 0 when empty.
fn median(xs: &[f64]) -> f64 {
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    }
}

/// What each family costs, in default-tier walks (eval/RULE.md, "Budget").
#[derive(Debug, Default)]
struct Budget {
    /// Median seconds of one default walk on the clean implementation (run 3c; 3b used the
    /// mean).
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
        let walk = median(&walks);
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

#[allow(clippy::too_many_arguments)]
fn run(
    p: Protocol,
    roots: &Roots,
    set: Set,
    shard: Option<(usize, usize)>,
    only: &[String],
    resume: bool,
    arm: Arm,
    base_only: bool,
    seed_range: Option<(u64, u64)>,
    family_filter: &[String],
) -> ExitCode {
    let keep = |f: &str| family_filter.is_empty() || family_filter.iter().any(|g| g == f);
    let replayed: Vec<&str> = FAMILIES.iter().copied().filter(|f| keep(f)).collect();
    let swarm = if arm == Arm::S60 {
        match swarm_actions(p, roots) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        vec![]
    };
    let weights = match arm.weights(p) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let root = p.root(roots);
    if matches!(set, Set::Seeded | Set::SpecSeeded) && !set_path(p, set).exists() {
        eprintln!("{} has no hand-seeded mutants of that kind", p.name());
        return ExitCode::SUCCESS;
    }
    let frozen: MutantSet = read_json(&set_path(p, set));
    let measure_path = measure_path(p, arm);
    let measured = read_jsonl(&measure_path);
    if measured.is_empty() {
        eprintln!(
            "no {}; run `cargo xtask eval measure {} --arm {:?}` first",
            measure_path.display(),
            p.name(),
            arm
        );
        return ExitCode::FAILURE;
    }
    // Each family's cost comes from d60's measure (only d60 generates them), in this arm's
    // walks.
    let budget = {
        let mut b = Budget::of(&measured);
        if arm != Arm::D60 {
            let d60 = Budget::of(&read_jsonl(&self::measure_path(p, Arm::D60)));
            b.extra = d60
                .family
                .iter()
                .chain(d60.operator.iter())
                .map(|(k, s)| {
                    (
                        k.clone(),
                        if b.walk > 0.0 {
                            (s / b.walk).ceil() as u32
                        } else {
                            0
                        },
                    )
                })
                .collect();
        }
        b
    };
    let seeds: Vec<u64> = match seed_range {
        Some((a, b)) => (a..=b).collect(),
        None => measured
            .iter()
            .filter(|r| r["kind"] == "walk")
            .filter_map(|r| r["seed"].as_u64())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    };
    // Run 3c (seeds given): every arm walks the same time per seed as D60's 10 walks.
    let walks = if seed_range.is_some() {
        let t_d60 = if arm == Arm::D60 {
            budget.walk
        } else {
            Budget::of(&read_jsonl(&self::measure_path(p, Arm::D60))).walk
        };
        equal_time_walks(t_d60, budget.walk)
    } else {
        measured
            .iter()
            .filter(|r| r["kind"] == "walk")
            .filter_map(|r| r["index"].as_u64())
            .max()
            .map_or(0, |m| m as u32 + 1)
    };
    let families: Vec<(&str, u32)> = replayed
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
    let limit = mutant_limit(Duration::from_secs_f64(clean * TIMEOUT_FACTOR) + TIMEOUT_SLACK);
    let runs = runs_dir(p, arm, base_only, seed_range);
    std::fs::create_dir_all(&runs).unwrap();
    let d60_runs = runs_dir(p, Arm::D60, false, seed_range);
    let slot = shard.map_or("all".into(), |(k, n)| format!("{k}of{n}"));
    let scratch = if set.of_spec() {
        Scratch::of(p, &root, &format!("spec-{slot}"), &[p.spec().0])
    } else {
        Scratch::new(p, &root, &slot)
    };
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
            end(
                "unviable",
                json!(if set.of_spec() {
                    "spec-freeze"
                } else {
                    "cargo-mutants --check"
                }),
            );
            continue;
        }
        if let Err(e) = scratch.apply(m.file.as_deref(), Some(&m.change)) {
            end("unapplied", json!(e));
            continue;
        }
        if let Err(log) = scratch.build(p) {
            end("unviable", json!(log));
            continue;
        }
        // d300 and w60 replay no families: they walk the base budget plus the most extra walks
        // of any group that killed this mutant in d60 (none: the base budget).
        let walk_limit = if base_only {
            Some(walks)
        } else if arm != Arm::D60 {
            let killers = killing_groups(&read_jsonl(&d60_runs.join(format!("{}.jsonl", m.id))));
            Some(
                walks
                    + killers
                        .iter()
                        .filter_map(|g| budget.extra.get(g))
                        .copied()
                        .max()
                        .unwrap_or(0),
            )
        } else {
            None
        };
        let replays = arm == Arm::D60 && !base_only;
        scratch.write_plan(&merged(
            json!({
                "mode": "mutant",
                "out": out,
                "witnesses": eval_dir().join("witnesses").join(p.measured_as().name()),
                "families": if replays { replayed.as_slice() } else { &[] },
                "seeds": seeds,
                "walks": walks,
                "extra": families,
                "steps": arm.steps(),
                "weights": weights,
                "swarm": swarm,
                "walk_limit": walk_limit,
                "plain": replays,
                "regenerate": set.of_spec() && replays,
                "corpora": if replays {
                    corpora(p, set.of_spec().then_some(m.id.as_str()), &replayed)
                } else {
                    vec![]
                },
            }),
            p.model_overrides(),
        ));
        let started = Instant::now();
        let status = match scratch.run(p, limit) {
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
    scratch.apply(None, None).unwrap();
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

/// One arm of the eval (implementation mutants, or spec mutants: wrong models): a section per
/// target, then the arm's shortlist. Returns whether each group is shortlisted on this arm.
fn arm(set: Set, triage: &BTreeMap<String, Triage>, md: &mut String) -> BTreeMap<String, bool> {
    let spec = set.of_spec();
    let arm_name = if spec {
        "wrong-model arm"
    } else {
        "implementation arm"
    };
    // counted[group][protocol] = triaged real kills the default misses at the group's budget.
    let mut counted: BTreeMap<String, BTreeMap<Protocol, Vec<String>>> = BTreeMap::new();
    let mut pending: Vec<String> = vec![];
    let mut sufficient: BTreeMap<Protocol, bool> = BTreeMap::new();
    let (mut pool_mutants, mut pool_targets) = (0, 0);
    for p in Protocol::ALL {
        let path = set_path(p, set);
        if !path.exists() {
            continue;
        }
        let set: MutantSet = read_json(&path);
        let measured = read_jsonl(
            &eval_dir()
                .join("measure")
                .join(format!("{}.jsonl", p.name())),
        );
        if measured.is_empty() {
            // Not measured (a confirmation target nothing called for): no section.
            continue;
        }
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
        let pooled = spec || p.pooled();
        sufficient.insert(p, pooled);
        if pooled {
            pool_mutants += viable;
            pool_targets += 1;
        }
        if seeds.len() as u64 != SEEDS || base != WALKS {
            writeln!(md, "**{}: measured with {} seeds x {base} walks, not the pre-registered {SEEDS} x {WALKS}; nothing below counts.**\n", p.name(), seeds.len()).unwrap();
            sufficient.insert(p, false);
        }
        writeln!(md, "## {} ({arm_name})\n", p.name()).unwrap();
        writeln!(
            md,
            "{} mutants from {} at {}, {viable} {}; {} tier, {}. Default: {} seeds x {base} walks of up to {STEPS} steps, strict, every input probed in every state; one walk {:.1}s.\n",
            set.mutants.len(),
            set.tool,
            &set.source_commit[..set.source_commit.len().min(7)],
            if spec { "run (wrong models, and same-count mutants that may be equivalent; the rest unviable, self-caught or unbounded)" } else { "compile" },
            p.tier(),
            if pooled { "pooled" } else { "confirmation only" },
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
    pending.sort();
    pending.dedup();
    writeln!(md, "## Shortlist, {arm_name}\n").unwrap();
    let (min_mutants, min_targets) = if spec {
        (MIN_SPEC_MUTANTS, MIN_SPEC_TARGETS)
    } else {
        (MIN_MUTANTS, MIN_TARGETS)
    };
    let pool_ok = pool_mutants >= min_mutants && pool_targets >= min_targets;
    writeln!(
        md,
        "Pool: {pool_mutants} {} over {pool_targets} targets ({}).\n",
        if spec {
            "spec mutants run"
        } else {
            "compiling mutants"
        },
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
    let mut verdicts = BTreeMap::new();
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
                "shortlisted"
            } else {
                "not shortlisted"
            }
        )
        .unwrap();
        verdicts.insert(g, shortlisted);
    }
    if !pending.is_empty() {
        writeln!(
            md,
            "\nAwaiting triage (not counted): {}.",
            pending.join(", ")
        )
        .unwrap();
    }
    verdicts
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
    let implementation = arm(Set::Machine, &triage, &mut md);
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
    let wrong_model = if Protocol::ALL
        .iter()
        .any(|p| set_path(*p, Set::Spec).exists())
    {
        arm(Set::Spec, &triage, &mut md)
    } else {
        BTreeMap::new()
    };
    writeln!(
        md,
        "\n## Decision (a group stays if shortlisted on either arm)\n"
    )
    .unwrap();
    writeln!(
        md,
        "| family or operator | implementation arm | wrong-model arm | verdict |\n|---|---|---|---|"
    )
    .unwrap();
    let groups: BTreeSet<&String> = implementation.keys().chain(wrong_model.keys()).collect();
    let mark = |v: Option<&bool>| match v {
        Some(true) => "shortlisted",
        Some(false) => "not shortlisted",
        None => "no kills",
    };
    for g in groups {
        let (a, b) = (implementation.get(g), wrong_model.get(g));
        let stays = a == Some(&true) || b == Some(&true);
        writeln!(
            md,
            "| {g} | {} | {} | {} |",
            mark(a),
            mark(b),
            if stays {
                "stays"
            } else {
                "cut proposed (Josh rules)"
            }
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
        Cmd::SpecFreeze { protocol, roots } => spec_freeze(protocol, &roots),
        Cmd::DelFreeze { protocol, roots } => del_freeze(protocol, &roots),
        Cmd::Measure {
            protocol,
            roots,
            seeds,
            walks,
            threads,
            arm,
            first_seed,
        } => measure(protocol, &roots, seeds, walks, threads, arm, first_seed),
        Cmd::Run {
            protocol,
            roots,
            set,
            shard,
            mutants,
            resume,
            arm,
            base_only,
            seeds,
            families,
        } => run(
            protocol, &roots, set, shard, &mutants, resume, arm, base_only, seeds, &families,
        ),
        Cmd::ReplayTime {
            protocol,
            roots,
            repeat,
        } => replay_time(protocol, &roots, repeat),
        Cmd::Report => report(),
    }
}
