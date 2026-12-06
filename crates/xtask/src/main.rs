//! `cargo xtask shrink [paxos|multipaxos|inbox|ring|circbuf|memref|unrelated] [MUTANT...]`: seeds each bug, walks the model at
//! random, replays the walks, and shrinks the failing ones with each variant of
//! `harness::shrink`, writing `target/shrink/PROTOCOL/MUTANT.jsonl` and a table.
//!
//! `cargo xtask mutants [paxos|multipaxos|inbox|ring|circbuf|memref|unrelated]`: seeds each known bug of a protocol into
//! `crates/consensus`, runs its replay tests, and prints which bugs the model-generated tests
//! catch. Each file is restored after
//! its run, also when the run fails.
//!
//! `cargo xtask refusals [--fold]`: seeds each refusal bug of `LOSSY_MUTANTS`, runs the lossy
//! driver's refusals test, and prints the refusal arms' metrics (see `refusals.rs`). With
//! `--fold` it only folds the records already in `target/refusals`.

mod eval;
mod refusals;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

struct Mutant {
    name: &'static str,
    bug: &'static str,
    file: &'static str,
    from: &'static str,
    to: &'static str,
}

const PAXOS: &str = "crates/consensus/src/paxos.rs";

const PAXOS_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "accept-below-promise",
        bug: "an acceptor votes in a ballot lower than one it promised",
        file: PAXOS,
        from: "if accept.bal < self.max_bal {",
        to: "if accept.bal + 1 < self.max_bal {",
    },
    Mutant {
        name: "promise-on-equal",
        bug: "an acceptor promises again in the ballot it already joined (>= instead of >)",
        file: PAXOS,
        from: "if bal <= self.max_bal {",
        to: "if bal < self.max_bal {",
    },
    Mutant {
        name: "promise-omits-vote",
        bug: "a 1b message leaves out the acceptor's last vote",
        file: PAXOS,
        from: "mbal: self.max_vbal,\n            mval: self.max_val.clone(),",
        to: "mbal: NONE,\n            mval: None,",
    },
    Mutant {
        name: "ignore-highest-vote",
        bug: "a leader proposes any value even when a quorum member already voted",
        file: PAXOS,
        from: "None => true,",
        to: "_ => true,",
    },
    Mutant {
        name: "vote-keeps-old-ballot",
        bug: "an acceptor's vote doesn't update max_vbal",
        file: PAXOS,
        from: "self.max_vbal = accept.bal;",
        to: "let _ = accept.bal;",
    },
    Mutant {
        name: "propose-twice",
        bug: "a ballot's leader proposes a second value in the same ballot",
        file: PAXOS,
        from: "if self.proposed.contains(&bal) {",
        to: "if false && self.proposed.contains(&bal) {",
    },
    Mutant {
        name: "propose-without-quorum",
        bug: "a leader proposes once any acceptor of a quorum promised",
        file: PAXOS,
        from: "if !q.iter().all(|a|",
        to: "if !q.iter().any(|a|",
    },
    Mutant {
        name: "refusal-with-effect",
        bug: "an acceptor refuses a stale 2a but records its ballot as its last vote",
        file: PAXOS,
        from: "if accept.bal < self.max_bal {",
        to: "if accept.bal < self.max_bal {\n            self.max_vbal = accept.bal;",
    },
    Mutant {
        name: "refuse-skipped-ballot",
        bug: "an acceptor refuses a prepare that skips a ballot (a refusal the model forbids)",
        file: PAXOS,
        from: "if bal <= self.max_bal {",
        to: "if bal <= self.max_bal || bal > self.max_bal + 1 {",
    },
    Mutant {
        name: "vote-skips-promise",
        bug: "a vote doesn't raise max_bal",
        file: PAXOS,
        from: "self.max_bal = accept.bal;",
        to: "let _ = accept.bal;",
    },
    Mutant {
        name: "vote-keeps-old-value",
        bug: "a second vote keeps the first vote's value",
        file: PAXOS,
        from: "self.max_val = Some(accept.val.clone());",
        to: "if self.max_val.is_none() {\n            self.max_val = Some(accept.val.clone());\n        }",
    },
    Mutant {
        name: "lowest-vote-wins",
        bug: "a leader takes the vote in the lowest ballot, not the highest",
        file: PAXOS,
        from: "map(|m| m.mbal).max()",
        to: "map(|m| m.mbal).min()",
    },
];

const MULTIPAXOS: &str = "crates/consensus/src/multipaxos.rs";

const MULTIPAXOS_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "prepare-on-equal",
        bug: "a replica answers a prepare in the ballot it already knows",
        file: MULTIPAXOS,
        from: "if m.bal <= self.bal_max_known {",
        to: "if m.bal < self.bal_max_known {",
    },
    Mutant {
        name: "prepare-keeps-accepting",
        bug: "a new ballot leaves accepting slots accepting instead of preparing them again",
        file: MULTIPAXOS,
        from: "            if inst.status == Status::Accepting {\n                inst.status = Status::Preparing;",
        to: "            if false {\n                inst.status = Status::Preparing;",
    },
    Mutant {
        name: "prepare-minority",
        bug: "a leader's ballot is prepared once any reply arrives",
        file: MULTIPAXOS,
        from: "if prs.len() < self.majority {",
        to: "if prs.is_empty() {",
    },
    Mutant {
        name: "peak-lowest-vote",
        bug: "a new leader re-proposes the lowest-ballot vote it hears of, not the highest",
        file: MULTIPAXOS,
        from: ".max_by_key(|v| v.bal)",
        to: ".min_by_key(|v| v.bal)",
    },
    Mutant {
        name: "forget-voted-slot",
        bug: "a new leader doesn't re-propose an empty slot that a reply voted in",
        file: MULTIPAXOS,
        from: "|| (inst.status == Status::Empty && peak.is_some());",
        to: ";",
    },
    Mutant {
        name: "propose-unprepared",
        bug: "a leader takes a request before its ballot is prepared",
        file: MULTIPAXOS,
        from: "        if self.leader.as_ref() != Some(&self.id) || self.bal_prepared != self.bal_max_known {\n            return None;\n        }\n        let i",
        to: "        if self.leader.as_ref() != Some(&self.id) {\n            return None;\n        }\n        let i",
    },
    Mutant {
        name: "propose-duplicate",
        bug: "a leader proposes a pending command that is already in a slot",
        file: MULTIPAXOS,
        from: ".find(|c| !self.insts.iter().any(|i| i.cmd.as_ref() == Some(c)))?",
        to: ".next()?",
    },
    Mutant {
        name: "accept-below-known",
        bug: "a replica votes for an accept in a ballot below one it knows",
        file: MULTIPAXOS,
        from: "if m.bal < self.bal_max_known || m.bal <= voted {",
        to: "if m.bal <= voted {",
    },
    Mutant {
        name: "commit-minority",
        bug: "a leader commits a slot once any replica accepted it",
        file: MULTIPAXOS,
        from: "if votes < self.majority {",
        to: "if votes == 0 {",
    },
    Mutant {
        name: "ack-new-value",
        bug: "the client is told the value after its command, not before",
        file: MULTIPAXOS,
        from: "        let before = self.kvalue.clone();\n        if let Some(w) = cmd.as_ref().and_then(Command::writes) {\n            self.kvalue = Some(w);\n        }",
        to: "        if let Some(w) = cmd.as_ref().and_then(Command::writes) {\n            self.kvalue = Some(w);\n        }\n        let before = self.kvalue.clone();",
    },
    Mutant {
        name: "refuse-later-notice",
        bug: "a follower refuses the commit notice of any slot after the first (a refusal the model forbids)",
        file: MULTIPAXOS,
        from: "if !notices.contains(&notice) {",
        to: "if !notices.contains(&notice) || s > 1 {",
    },
];

const MULTIPAXOS_TIERS: &[(&str, &str)] = &[
    ("actions", "every_action_witness_conforms"),
    ("generated guards", "every_guard_witness_conforms"),
    ("+ strict", "every_guard_witness_conforms_strictly"),
    (
        "+ all probes",
        "every_guard_witness_conforms_strictly_under_probes",
    ),
    (
        "guards + writes, strict",
        "every_write_witness_conforms_strictly",
    ),
    (
        "writes at 3 ballots",
        "every_write_witness_conforms_strictly_at_three_ballots",
    ),
];

struct Protocol {
    package: &'static str,
    mutants: &'static [Mutant],
    tiers: &'static [(&'static str, &'static str)],
    /// Whether the replay tests have `shortest_failing`, a search for the shortest failing
    /// input that `shrink` scores each case against.
    shortest: bool,
}

const CIRCBUF: &str = "crates/consensus/src/circbuf.rs";

/// quickcheck-state-machine's CircularBuffer bugs (test/CircularBuffer.hs), each with the
/// minimal counterexample the source documents. Its `NoSizeCheck` is a bug in the source's
/// model, not its implementation, so it isn't here.
const CIRCBUF_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "full-is-empty",
        bug: "a ring of n cells, so a full buffer looks empty (source: new 1, put, len)",
        file: CIRCBUF,
        from: "cells: vec![0; capacity + 1],",
        to: "cells: vec![0; capacity],",
    },
    Mutant {
        name: "bad-rem",
        bug: "the length uses a truncating remainder (source: new 1, put, get, put, len)",
        file: CIRCBUF,
        from: "(self.top - self.bot).rem_euclid(self.size())",
        to: "(self.top - self.bot) % self.size()",
    },
    Mutant {
        name: "still-bad-rem",
        bug: "the length is the truncating remainder's absolute value (source: new 2, put, get, put, put, len)",
        file: CIRCBUF,
        from: "(self.top - self.bot).rem_euclid(self.size())",
        to: "((self.top - self.bot) % self.size()).abs()",
    },
];

const MEMREF: &str = "crates/consensus/src/memref.rs";

/// quickcheck-state-machine's MemoryReference bugs (test/MemoryReference.hs). The source
/// states no minimal counterexample for them.
const MEMREF_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "logic",
        bug: "a write of 5 to 10 stores one more",
        file: MEMREF,
        from: "        self.value = x;",
        to: "        self.value = if (5..=10).contains(&x) { x + 1 } else { x };",
    },
    Mutant {
        name: "race",
        bug: "an increment writes what it read at its start plus one, losing an overlapping increment",
        file: MEMREF,
        from: "        self.reads.remove(p)?;\n        self.value += 1;",
        to: "        let read = self.reads.remove(p)?;\n        self.value = read + 1;",
    },
];

const UNRELATED: &str = "crates/consensus/src/unrelated.rs";

/// Hypothesis's UnrelatedCall (tests/nocover/test_stateful.py), whose shrunk case the
/// source asserts: add_a(0), f(a_0), unrelated(0), invariant().
const UNRELATED_MUTANTS: &[Mutant] = &[Mutant {
    name: "check-after-all-three",
    bug: "`check` fails once add_a, f and unrelated were all called",
    file: UNRELATED,
    from: "        Ok(())\n    }\n\n    pub fn added",
    to: "        if self.called_f && self.called_unrelated && !self.added.is_empty() {\n            return Err(\"all three were called\".to_string());\n        }\n        Ok(())\n    }\n\n    pub fn added",
}];

const RAFTRS: &str = "vendor/raft-rs/src/raft.rs";

/// raft-rs's two known bugs, put back: the vendored code carries their fixes.
const RAFTRS_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "issue-511-prevote-term-zero",
        bug: "a node at term 0 that rejects a pre-vote for priority panics in send() (tikv/raft-rs#511)",
        file: RAFTRS,
        from: "            if m.term == 0 && !term0_prevote_reject {",
        to: "            if m.term == 0 {",
    },
    Mutant {
        name: "pr-597-priority-blocks-transfer",
        bug: "a leader-transfer vote is rejected by the priority check (tikv/raft-rs PR 597)",
        file: RAFTRS,
        from: "                    && (force\n                        || m.index > self.raft_log.last_index()",
        to: "                    && (m.index > self.raft_log.last_index()",
    },
];

const BENCH_TIERS: &[(&str, &str)] = &[
    ("actions", "every_action_witness_conforms"),
    (
        "guards, strict, all probes",
        "every_guard_witness_conforms_strictly_under_probes",
    ),
];

const INBOX: &str = "crates/consensus/src/inbox.rs";

/// The inbox's bugs: all but the last show only after a task's window fills and wraps.
const INBOX_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "window-too-small",
        bug: "each task remembers one row fewer than a poll can serve again",
        file: INBOX,
        from: "tasks: Tasks::new(batch),",
        to: "tasks: Tasks::new(batch - 1),",
    },
    Mutant {
        name: "lookup-skips-last-slot",
        bug: "the duplicate check looks at every slot of the ring but the last",
        file: INBOX,
        from: "self.slots.iter().any(|s| *s == Some(row))",
        to: "self.slots[..self.slots.len() - 1].iter().any(|s| *s == Some(row))",
    },
    Mutant {
        name: "ring-wraps-to-one",
        bug: "the ring wraps to its second slot, so the first keeps its row forever",
        file: INBOX,
        from: "self.next = (self.next + 1) % self.slots.len();",
        to: "self.next = if self.next + 1 == self.slots.len() { 1 } else { self.next + 1 };",
    },
    Mutant {
        name: "remember-duplicates",
        bug: "a dropped duplicate is remembered again, pushing a newer row out of the window",
        file: INBOX,
        from: "if window.contains(row) {\n            return false;\n        }\n        window.remember(row);",
        to: "let seen = window.contains(row);\n        window.remember(row);\n        if seen {\n            return false;\n        }",
    },
    Mutant {
        name: "ack-whole-batch",
        bug: "a poll acks a whole batch even when it served fewer rows",
        file: INBOX,
        from: "self.cursor = served.end;",
        to: "self.cursor = served.start + self.batch;",
    },
];

const INBOX_TIERS: &[(&str, &str)] = &[
    ("actions", "every_action_witness_conforms"),
    (
        "guards, strict, all probes",
        "every_guard_witness_conforms_strictly_under_probes",
    ),
];

const RING: &str = "crates/consensus/src/ring.rs";

/// The four bugs of Hughes's circular buffer (quickcheck-state-machine's
/// test/CircularBuffer.hs), each seeded alone.
const RING_MUTANTS: &[Mutant] = &[
    Mutant {
        name: "no-size-check",
        bug: "a put into a full buffer is taken and overwrites the oldest item (NoSizeCheck)",
        file: RING,
        from: "if self.len() >= self.cap as i64 {",
        to: "if self.len() > self.cap as i64 {",
    },
    Mutant {
        name: "full-is-empty",
        bug: "the array has no spare cell, so a full buffer looks empty (FullIsEmpty)",
        file: RING,
        from: "arr: vec![0; cap + 1],",
        to: "arr: vec![0; cap],",
    },
    Mutant {
        name: "bad-rem",
        bug: "the length uses a remainder that is negative after the top wraps (BadRem)",
        file: RING,
        from: "(i - j).rem_euclid(n)",
        to: "(i - j) % n",
    },
    Mutant {
        name: "still-bad-rem",
        bug: "the length takes the absolute value of that remainder (StillBadRem)",
        file: RING,
        from: "(i - j).rem_euclid(n)",
        to: "((i - j) % n).abs()",
    },
];

const RING_TIERS: &[(&str, &str)] = &[
    ("actions", "every_action_witness_conforms"),
    (
        "guards, strict, all probes",
        "every_guard_witness_conforms_strictly_under_probes",
    ),
];

/// Puts a file back when dropped.
struct Restore {
    path: PathBuf,
    original: String,
}

impl Drop for Restore {
    fn drop(&mut self) {
        std::fs::write(&self.path, &self.original).expect("restore the mutated file");
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The replay tests, one per tier of generated behaviors.
const PAXOS_TIERS: &[(&str, &str)] = &[
    ("actions", "every_action_witness_conforms"),
    (
        "goals + probes",
        "every_coverage_goal_conforms_under_probes",
    ),
    ("+ strict", "every_coverage_goal_conforms_strictly"),
    ("generated guards", "every_guard_witness_conforms"),
    ("+ strict", "every_guard_witness_conforms_strictly"),
    (
        "+ all probes",
        "every_guard_witness_conforms_strictly_under_probes",
    ),
    (
        "guards + writes, strict",
        "every_write_witness_conforms_strictly",
    ),
];

/// Runs one replay test; true when it passes, so the mutant survives, and the witnesses
/// that failed.
fn replay(package: &str, test: &str) -> (bool, String) {
    let out = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "-p", package, "--test", "replay"])
        .args(["--", "--exact", "--nocapture", test])
        .current_dir(root())
        .output()
        .expect("run cargo test");
    let log = String::from_utf8_lossy(&out.stderr);
    let caught_by: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("FAIL"))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert!(
        out.status.success() || log.contains(" steps "),
        "the replay test didn't run:\n{log}"
    );
    (out.status.success(), caught_by.join(", "))
}

/// Applies mutant `m` until the returned guard drops.
fn mutate(m: &Mutant) -> Restore {
    let path = root().join(m.file);
    let original = std::fs::read_to_string(&path).expect("read the file to mutate");
    assert_eq!(
        original.matches(m.from).count(),
        1,
        "{}: `{}` must occur once",
        m.name,
        m.from
    );
    std::fs::write(&path, original.replace(m.from, m.to)).expect("write the mutant");
    Restore { path, original }
}

fn median(mut xs: Vec<f64>) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

/// Runs a driver's ignored `shrink_walks` test with `env`, and reads the records it wrote.
fn shrink_walks(package: &str, out: &Path, env: &[(&str, String)]) -> Vec<serde_json::Value> {
    let status = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "-p", package, "--test", "replay"])
        .args(["--", "--ignored", "--exact", "shrink_walks", "--nocapture"])
        .env("SHRINK_OUT", out)
        .envs(env.iter().map(|(k, v)| (*k, v)))
        .current_dir(root())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("run cargo test");
    assert!(status.success(), "shrink_walks failed to run");
    let text = std::fs::read_to_string(out).expect("read the records");
    text.lines()
        .map(|l| serde_json::from_str(l).expect("a JSON record"))
        .collect()
}

/// `cargo xtask shrink`: per mutant, the walk tier's verdict and each variant's shrinking.
/// With `--pin`, each bug is also shrunk once with `best` and pinned under
/// `target/shrink/PROTOCOL/pins/MUTANT/` ([`harness::pin`]).
fn shrink(protocol: &Protocol, name: &str, only: &[String], pin: bool) -> ExitCode {
    let dir = root().join("target/shrink").join(name);
    std::fs::create_dir_all(&dir).expect("create target/shrink");
    let pins = |mutant: &str| -> Vec<(&str, String)> {
        if pin {
            let d = dir.join("pins").join(mutant);
            vec![("SHRINK_PINS", d.to_string_lossy().to_string())]
        } else {
            vec![]
        }
    };
    let run = |out: &Path, env: &[(&str, String)]| shrink_walks(protocol.package, out, env);
    let shortest = |out: &Path| -> String {
        let status = Command::new(env!("CARGO"))
            .args([
                "test",
                "--quiet",
                "-p",
                protocol.package,
                "--test",
                "replay",
            ])
            .args([
                "--",
                "--ignored",
                "--exact",
                "shortest_failing",
                "--nocapture",
            ])
            .env("SHRINK_OUT", out)
            .current_dir(root())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run cargo test");
        assert!(status.success(), "shortest_failing failed to run");
        let text = std::fs::read_to_string(out).expect("read the record");
        let r: serde_json::Value = serde_json::from_str(text.trim()).expect("a JSON record");
        r["length"]
            .as_u64()
            .map_or_else(|| format!("none up to {}", r["max"]), |n| n.to_string())
    };
    let base = run(&dir.join("none.jsonl"), &[]);
    let false_alarms = base
        .iter()
        .filter(|r| r["kind"] == "walk" && !r["signature"].is_null())
        .count();
    println!(
        "without mutants: {false_alarms} of {} walks fail\n",
        base.len()
    );
    println!(
        "| mutant | walks failing | variant | walk | truncated | shrunk (median, min-max) | distinct cases | shortest | candidates | trace calls | seconds | other bug rejected | passing neighbour |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut pinned = vec![];
    let (mut caught, mut total) = (0, 0);
    for m in protocol.mutants {
        if !only.is_empty() && !only.iter().any(|n| n == m.name) {
            continue;
        }
        total += 1;
        let (records, least) = {
            let _restore = mutate(m);
            let records = run(&dir.join(format!("{}.jsonl", m.name)), &pins(m.name));
            let least = if protocol.shortest {
                shortest(&dir.join(format!("{}.shortest.jsonl", m.name)))
            } else {
                String::new()
            };
            (records, least)
        };
        for r in records.iter().filter(|r| r["kind"] == "pin") {
            pinned.push(match r["error"].as_str() {
                Some(e) => format!("{}: seed {}: error: {e}", m.name, r["seed"]),
                None => format!(
                    "{}: seed {}: {} inputs, {}/{} ({})",
                    m.name,
                    r["seed"],
                    r["length"],
                    r["pin"]["dir"].as_str().unwrap_or_default(),
                    r["pin"]["hash"].as_str().unwrap_or_default(),
                    r["pin"]["files"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|f| format!(
                            "{} {}",
                            f["file"]
                                .as_str()
                                .unwrap_or_default()
                                .split_once('.')
                                .map_or("", |x| x.1),
                            f["wrote"].as_str().unwrap_or_default()
                        ))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            });
        }
        let walks: Vec<_> = records.iter().filter(|r| r["kind"] == "walk").collect();
        let failing = walks.iter().filter(|r| !r["signature"].is_null()).count();
        caught += usize::from(failing > 0);
        if failing == 0 {
            println!(
                "| {} | 0 of {} | | | | | | {least} | | | | | |",
                m.name,
                walks.len()
            );
            continue;
        }
        let shrunk: Vec<_> = records.iter().filter(|r| r["kind"] == "shrunk").collect();
        let mut variants: Vec<String> = vec![];
        for r in &shrunk {
            let v = r["variant"].as_str().unwrap_or_default().to_string();
            if !variants.contains(&v) {
                variants.push(v);
            }
        }
        for v in variants {
            let rs: Vec<_> = shrunk
                .iter()
                .filter(|r| r["variant"] == v.as_str() && r["error"].is_null())
                .collect();
            let errors = shrunk
                .iter()
                .filter(|r| r["variant"] == v.as_str() && !r["error"].is_null())
                .count();
            let f = |key: &str| median(rs.iter().filter_map(|r| r[key].as_f64()).collect());
            let s =
                |key: &str| median(rs.iter().filter_map(|r| r["stats"][key].as_f64()).collect());
            let lens: Vec<u64> = rs.iter().filter_map(|r| r["length"].as_u64()).collect();
            let other: u64 = rs
                .iter()
                .filter_map(|r| r["stats"]["other_bug"].as_u64())
                .sum();
            let pass = rs.iter().filter(|r| !r["pass"].is_null()).count();
            // Canonical repros (TSTL's measure): how many different texts the cases shrank to.
            let distinct = rs
                .iter()
                .map(|r| r["case"].to_string())
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            println!(
                "| {} | {failing} of {} | {v}{} | {} | {} | {} ({}-{}) | {distinct} | {least} | {} | {} | {:.1} | {other} | {pass} of {} |",
                m.name,
                walks.len(),
                if errors > 0 {
                    format!(" ({errors} errors)")
                } else {
                    String::new()
                },
                f("walk"),
                f("truncated"),
                f("length"),
                lens.iter().min().unwrap_or(&0),
                lens.iter().max().unwrap_or(&0),
                s("candidates"),
                s("trace_calls"),
                s("seconds"),
                rs.len(),
            );
        }
    }
    println!("\nwalks: {caught} of {total} mutants caught");
    if pin {
        println!("\npinned under {}:", dir.join("pins").display());
        for p in pinned {
            println!("- {p}");
        }
    }
    ExitCode::SUCCESS
}

/// The walk settings a protocol's golden pins are found with: the seeds tried for each
/// mutant (the first failing walk is pinned), and the probing.
fn golden_settings(name: &str) -> Vec<(&'static str, String)> {
    let (seeds, probe_every) = match name {
        "paxos" => ("1..11", "3"),
        // Strict probes over Multi-Paxos's 144 inputs cost about 30 s a state probed, so
        // probe only the first and last states.
        "multipaxos" => ("1..4", "1000"),
        _ => ("1..21", "1"),
    };
    vec![
        ("SHRINK_SEEDS", seeds.to_string()),
        ("SHRINK_PROBE_EVERY", probe_every.to_string()),
        ("SHRINK_STRICT", "1".to_string()),
        ("SHRINK_STEPS", "60".to_string()),
        ("SHRINK_VARIANTS", String::new()),
        ("SHRINK_PIN_MAX", "1".to_string()),
    ]
}

/// `cargo xtask pin PROTOCOL`: walks the model against the implementation as it is (no
/// mutant), and pins each bug it finds, shrunk with `best`, under the driver's `pins/`, to be
/// committed with the fix. `SHRINK_*` in the environment override the golden settings.
fn pin(protocol: &Protocol, name: &str) -> ExitCode {
    let dir = root().join("crates/drivers").join(name).join("pins");
    let scratch = root().join("target/shrink").join(name);
    std::fs::create_dir_all(&scratch).expect("create target/shrink");
    let mut env: Vec<(&str, String)> = golden_settings(name)
        .into_iter()
        .filter(|(k, _)| *k != "SHRINK_PIN_MAX" && std::env::var_os(k).is_none())
        .collect();
    env.push(("SHRINK_PINS", dir.to_string_lossy().to_string()));
    let records = shrink_walks(protocol.package, &scratch.join("pin.jsonl"), &env);
    let walks = records.iter().filter(|r| r["kind"] == "walk").count();
    let failing = records
        .iter()
        .filter(|r| r["kind"] == "walk" && !r["signature"].is_null())
        .count();
    println!("{failing} of {walks} walks fail");
    let mut errors = 0;
    for r in records.iter().filter(|r| r["kind"] == "pin") {
        match r["error"].as_str() {
            Some(e) => {
                errors += 1;
                println!("- seed {}: error: {e}", r["seed"]);
            }
            None => println!(
                "- seed {}: {} inputs, {}/{}: {}",
                r["seed"],
                r["length"],
                r["pin"]["dir"].as_str().unwrap_or_default(),
                r["pin"]["hash"].as_str().unwrap_or_default(),
                r["pin"]["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|f| f["wrote"].as_str().unwrap_or_default().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
    if errors > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Every file under `dir`, by path relative to it, with its bytes.
fn files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("read a pin");
                out.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    out
}

/// `cargo xtask golden [write|check]`: one pinned case per mutant under
/// `crates/xtask/golden/PROTOCOL/MUTANT/`, a test of the shrinker.
///
/// `write` seeds each mutant, walks with [`golden_settings`], and pins the first failing walk's
/// bug, shrunk with `best`, never overwriting a file. `check` seeds each mutant that has a
/// golden pin and checks two things: the pin's case still fails with its read's signature and
/// its passing input passes (`pinned_cases_show_their_bug`), and shrinking the same walk again
/// (the seed in the read) writes the same files, byte for byte. Without mutants the golden pins
/// are regression cases that must pass (`golden_pins_pass`, in `cargo test`).
fn golden(protocol: &Protocol, name: &str, write: bool, only: &[String]) -> ExitCode {
    let golden = root().join("crates/xtask/golden").join(name);
    let scratch = root().join("target/golden").join(name);
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("create target/golden");
    let mut failures = 0;
    for m in protocol.mutants {
        if !only.is_empty() && !only.iter().any(|n| n == m.name) {
            continue;
        }
        let dir = golden.join(m.name);
        let started = std::time::Instant::now();
        if write {
            let _restore = mutate(m);
            let mut env = golden_settings(name);
            env.push(("SHRINK_PINS", dir.to_string_lossy().to_string()));
            let records = shrink_walks(
                protocol.package,
                &scratch.join(format!("{}.jsonl", m.name)),
                &env,
            );
            let pins: Vec<_> = records.iter().filter(|r| r["kind"] == "pin").collect();
            match pins.first() {
                None => println!("{}: no failing walk, no golden pin", m.name),
                Some(r) if !r["error"].is_null() => {
                    failures += 1;
                    println!("{}: error: {}", m.name, r["error"]);
                }
                Some(r) => println!(
                    "{}: seed {}, {} inputs: {}/{} {} ({:.0} s)",
                    m.name,
                    r["seed"],
                    r["length"],
                    r["pin"]["dir"].as_str().unwrap_or_default(),
                    r["pin"]["hash"].as_str().unwrap_or_default(),
                    r["pin"]["files"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|f| f["wrote"].as_str().unwrap_or_default().to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    started.elapsed().as_secs_f64()
                ),
            }
            continue;
        }
        let expected = files(&dir);
        let Some(seed) = expected
            .iter()
            .filter(|(p, _)| p.to_string_lossy().ends_with(".read.json"))
            .filter_map(|(_, b)| serde_json::from_slice::<serde_json::Value>(b).ok())
            .find_map(|r| r["found"]["seed"].as_u64())
        else {
            println!("{}: no golden pin", m.name);
            continue;
        };
        let _restore = mutate(m);
        // The pin still shows the bug, and its passing input passes.
        let out = Command::new(env!("CARGO"))
            .args([
                "test",
                "--quiet",
                "-p",
                protocol.package,
                "--test",
                "replay",
            ])
            .args([
                "--",
                "--ignored",
                "--exact",
                "pinned_cases_show_their_bug",
                "--nocapture",
            ])
            .env("SHRINK_PINS", &dir)
            .current_dir(root())
            .output()
            .expect("run cargo test");
        let replays = out.status.success();
        // Shrinking the same walk again pins the same files.
        let again = scratch.join(m.name);
        let mut env = golden_settings(name);
        env.retain(|(k, _)| *k != "SHRINK_SEEDS");
        env.push(("SHRINK_SEEDS", format!("{seed}..{}", seed + 1)));
        env.push(("SHRINK_PINS", again.to_string_lossy().to_string()));
        shrink_walks(
            protocol.package,
            &scratch.join(format!("{}.jsonl", m.name)),
            &env,
        );
        let got = files(&again);
        let same = got == expected;
        let ok = replays && same;
        failures += usize::from(!ok);
        println!(
            "{}: {} ({:.0} s){}{}",
            m.name,
            if ok { "ok" } else { "FAIL" },
            started.elapsed().as_secs_f64(),
            if replays {
                String::new()
            } else {
                format!(
                    "; the pin doesn't replay as its read says:\n{}",
                    String::from_utf8_lossy(&out.stderr)
                )
            },
            if same {
                String::new()
            } else {
                let differ: Vec<String> = expected
                    .keys()
                    .chain(got.keys())
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .filter(|k| expected.get(*k) != got.get(*k))
                    .map(|k| k.display().to_string())
                    .collect();
                format!(
                    "; shrinking again pins other files: {} (new ones in {})",
                    differ.join(", "),
                    again.display()
                )
            }
        );
    }
    if failures > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// A protocol by name (Paxos when none).
fn protocol(name: Option<&str>) -> Option<(Protocol, &'static str)> {
    Some(match name {
        None | Some("paxos") => (
            Protocol {
                package: "paxos-driver",
                mutants: PAXOS_MUTANTS,
                tiers: PAXOS_TIERS,
                shortest: false,
            },
            "paxos",
        ),
        Some("multipaxos") => (
            Protocol {
                package: "multipaxos-driver",
                mutants: MULTIPAXOS_MUTANTS,
                tiers: MULTIPAXOS_TIERS,
                shortest: false,
            },
            "multipaxos",
        ),
        Some("inbox") => (
            Protocol {
                package: "inbox-driver",
                mutants: INBOX_MUTANTS,
                tiers: INBOX_TIERS,
                shortest: false,
            },
            "inbox",
        ),
        Some("ring") => (
            Protocol {
                package: "ring-driver",
                mutants: RING_MUTANTS,
                tiers: RING_TIERS,
                shortest: false,
            },
            "ring",
        ),
        Some("memref") => (
            Protocol {
                package: "memref-driver",
                mutants: MEMREF_MUTANTS,
                tiers: BENCH_TIERS,
                shortest: true,
            },
            "memref",
        ),
        Some("unrelated") => (
            Protocol {
                package: "unrelated-driver",
                mutants: UNRELATED_MUTANTS,
                tiers: BENCH_TIERS,
                shortest: true,
            },
            "unrelated",
        ),
        Some("circbuf") => (
            Protocol {
                package: "circbuf-driver",
                mutants: CIRCBUF_MUTANTS,
                tiers: BENCH_TIERS,
                shortest: true,
            },
            "circbuf",
        ),
        _ => return None,
    })
}

const USAGE: &str = "usage: cargo xtask shrink [--pin] [PROTOCOL [MUTANT...]]
       cargo xtask golden [write|check] [PROTOCOL [MUTANT...]]
       cargo xtask pin PROTOCOL
       cargo xtask refusals
       cargo xtask mutants [PROTOCOL [MUTANT...]]
PROTOCOL: paxos|multipaxos|inbox|ring|circbuf|memref|unrelated";

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("eval") {
        return eval::main();
    }
    if std::env::args().nth(1).as_deref() == Some("refusals") {
        return refusals::main();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some("shrink" | "golden" | "pin") = args.first().map(String::as_str) {
        let pin = args.iter().any(|a| a == "--pin");
        let mut rest: Vec<&str> = args[1..]
            .iter()
            .map(String::as_str)
            .filter(|a| *a != "--pin")
            .collect();
        let golden = args[0] == "golden";
        let mode = if golden && matches!(rest.first(), Some(&"write" | &"check")) {
            rest.remove(0)
        } else {
            "check"
        };
        let Some((protocol, name)) = protocol(rest.first().copied()) else {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        };
        let only: Vec<String> = rest.iter().skip(1).map(|s| s.to_string()).collect();
        if args[0] == "pin" {
            return self::pin(&protocol, name);
        }
        return if golden {
            self::golden(&protocol, name, mode == "write", &only)
        } else {
            shrink(&protocol, name, &only, pin)
        };
    }
    let protocol = match (
        std::env::args().nth(1).as_deref(),
        std::env::args().nth(2).as_deref(),
    ) {
        (Some("mutants"), None | Some("paxos")) => Protocol {
            package: "paxos-driver",
            mutants: PAXOS_MUTANTS,
            tiers: PAXOS_TIERS,
            shortest: false,
        },
        (Some("mutants"), Some("multipaxos")) => Protocol {
            package: "multipaxos-driver",
            mutants: MULTIPAXOS_MUTANTS,
            tiers: MULTIPAXOS_TIERS,
            shortest: false,
        },
        (Some("mutants"), Some("inbox")) => Protocol {
            package: "inbox-driver",
            mutants: INBOX_MUTANTS,
            tiers: INBOX_TIERS,
            shortest: false,
        },
        (Some("mutants"), Some("memref")) => Protocol {
            package: "memref-driver",
            mutants: MEMREF_MUTANTS,
            tiers: BENCH_TIERS,
            shortest: true,
        },
        (Some("mutants"), Some("unrelated")) => Protocol {
            package: "unrelated-driver",
            mutants: UNRELATED_MUTANTS,
            tiers: BENCH_TIERS,
            shortest: true,
        },
        (Some("mutants"), Some("circbuf")) => Protocol {
            package: "circbuf-driver",
            mutants: CIRCBUF_MUTANTS,
            tiers: BENCH_TIERS,
            shortest: true,
        },
        (Some("mutants"), Some("ring")) => Protocol {
            package: "ring-driver",
            mutants: RING_MUTANTS,
            tiers: RING_TIERS,
            shortest: false,
        },
        _ => {
            eprintln!(
                "usage: [TIERS=test,...] cargo xtask mutants [paxos|multipaxos|inbox|ring|circbuf|memref|unrelated [MUTANT...]]"
            );
            return ExitCode::from(2);
        }
    };
    // `TIERS=test,test` runs only those tiers.
    let wanted: Vec<String> = std::env::var("TIERS")
        .map(|t| t.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let tiers: Vec<(&str, &str)> = protocol
        .tiers
        .iter()
        .copied()
        .filter(|(_, test)| wanted.is_empty() || wanted.iter().any(|w| w == test))
        .collect();
    let (package, tiers) = (protocol.package, tiers.as_slice());
    // Names after the protocol run only those mutants.
    let only: Vec<String> = std::env::args().skip(3).collect();
    for (_, test) in tiers {
        if !replay(package, test).0 {
            eprintln!("{test} fails without mutants; fix that first");
            return ExitCode::FAILURE;
        }
    }
    let names: Vec<&str> = tiers.iter().map(|(name, _)| *name).collect();
    println!("| mutant | bug | {} |", names.join(" | "));
    println!("|---|---|{}", "---|".repeat(tiers.len()));
    let mut caught = vec![0; tiers.len()];
    for m in protocol.mutants {
        if !only.is_empty() && !only.iter().any(|n| n == m.name) {
            continue;
        }
        let path = root().join(m.file);
        let original = std::fs::read_to_string(&path).expect("read the file to mutate");
        assert_eq!(
            original.matches(m.from).count(),
            1,
            "{}: `{}` must occur once",
            m.name,
            m.from
        );
        let _restore = Restore {
            path: path.clone(),
            original: original.clone(),
        };
        std::fs::write(&path, original.replace(m.from, m.to)).expect("write the mutant");
        let mut cells = vec![];
        for (i, (_, test)) in tiers.iter().enumerate() {
            let (survived, by) = replay(package, test);
            caught[i] += usize::from(!survived);
            cells.push(if survived {
                "missed".to_string()
            } else {
                format!("caught by {by}")
            });
        }
        println!("| {} | {} | {} |", m.name, m.bug, cells.join(" | "));
    }
    println!();
    for ((name, _), n) in tiers.iter().zip(caught) {
        println!(
            "{name}: {n} of {} mutants caught",
            if only.is_empty() {
                protocol.mutants.len()
            } else {
                only.len()
            }
        );
    }
    ExitCode::SUCCESS
}
