//! `cargo xtask shrink [paxos|multipaxos|inbox|ring] [MUTANT...]`: seeds each bug, walks the model at
//! random, replays the walks, and shrinks the failing ones with each variant of
//! `harness::shrink`, writing `target/shrink/PROTOCOL/MUTANT.jsonl` and a table.
//!
//! `cargo xtask mutants [paxos|multipaxos|inbox|ring]`: seeds each known bug of a protocol into
//! `crates/consensus`, runs its replay tests, and prints which bugs the model-generated tests
//! catch. Each file is restored after
//! its run, also when the run fails.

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
}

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

/// `cargo xtask shrink`: per mutant, the walk tier's verdict and each variant's shrinking.
fn shrink(protocol: &Protocol, name: &str, only: &[String]) -> ExitCode {
    let dir = root().join("target/shrink").join(name);
    std::fs::create_dir_all(&dir).expect("create target/shrink");
    let run = |out: &Path| {
        let status = Command::new(env!("CARGO"))
            .args([
                "test",
                "--quiet",
                "-p",
                protocol.package,
                "--test",
                "replay",
            ])
            .args(["--", "--ignored", "--exact", "shrink_walks", "--nocapture"])
            .env("SHRINK_OUT", out)
            .current_dir(root())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run cargo test");
        assert!(status.success(), "shrink_walks failed to run");
        let text = std::fs::read_to_string(out).expect("read the records");
        text.lines()
            .map(|l| serde_json::from_str(l).expect("a JSON record"))
            .collect::<Vec<serde_json::Value>>()
    };
    let base = run(&dir.join("none.jsonl"));
    let false_alarms = base
        .iter()
        .filter(|r| r["kind"] == "walk" && !r["signature"].is_null())
        .count();
    println!(
        "without mutants: {false_alarms} of {} walks fail\n",
        base.len()
    );
    println!(
        "| mutant | walks failing | variant | walk | truncated | shrunk (median, min-max) | candidates | trace calls | seconds | other bug rejected | passing neighbour |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|");
    let (mut caught, mut total) = (0, 0);
    for m in protocol.mutants {
        if !only.is_empty() && !only.iter().any(|n| n == m.name) {
            continue;
        }
        total += 1;
        let records = {
            let _restore = mutate(m);
            run(&dir.join(format!("{}.jsonl", m.name)))
        };
        let walks: Vec<_> = records.iter().filter(|r| r["kind"] == "walk").collect();
        let failing = walks.iter().filter(|r| !r["signature"].is_null()).count();
        caught += usize::from(failing > 0);
        if failing == 0 {
            println!("| {} | 0 of {} | | | | | | | | | |", m.name, walks.len());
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
            println!(
                "| {} | {failing} of {} | {v}{} | {} | {} | {} ({}-{}) | {} | {} | {:.1} | {other} | {pass} of {} |",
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
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("shrink") {
        let (protocol, name) = match std::env::args().nth(2).as_deref() {
            None | Some("paxos") => (
                Protocol {
                    package: "paxos-driver",
                    mutants: PAXOS_MUTANTS,
                    tiers: PAXOS_TIERS,
                },
                "paxos",
            ),
            Some("multipaxos") => (
                Protocol {
                    package: "multipaxos-driver",
                    mutants: MULTIPAXOS_MUTANTS,
                    tiers: MULTIPAXOS_TIERS,
                },
                "multipaxos",
            ),
            Some("inbox") => (
                Protocol {
                    package: "inbox-driver",
                    mutants: INBOX_MUTANTS,
                    tiers: INBOX_TIERS,
                },
                "inbox",
            ),
            Some("ring") => (
                Protocol {
                    package: "ring-driver",
                    mutants: RING_MUTANTS,
                    tiers: RING_TIERS,
                },
                "ring",
            ),
            Some(other) => {
                eprintln!(
                    "unknown protocol {other}; usage: cargo xtask shrink [paxos|multipaxos|inbox|ring [MUTANT...]]"
                );
                return ExitCode::from(2);
            }
        };
        let only: Vec<String> = std::env::args().skip(3).collect();
        return shrink(&protocol, name, &only);
    }
    let protocol = match (
        std::env::args().nth(1).as_deref(),
        std::env::args().nth(2).as_deref(),
    ) {
        (Some("mutants"), None | Some("paxos")) => Protocol {
            package: "paxos-driver",
            mutants: PAXOS_MUTANTS,
            tiers: PAXOS_TIERS,
        },
        (Some("mutants"), Some("multipaxos")) => Protocol {
            package: "multipaxos-driver",
            mutants: MULTIPAXOS_MUTANTS,
            tiers: MULTIPAXOS_TIERS,
        },
        (Some("mutants"), Some("inbox")) => Protocol {
            package: "inbox-driver",
            mutants: INBOX_MUTANTS,
            tiers: INBOX_TIERS,
        },
        (Some("mutants"), Some("ring")) => Protocol {
            package: "ring-driver",
            mutants: RING_MUTANTS,
            tiers: RING_TIERS,
        },
        _ => {
            eprintln!("usage: cargo xtask mutants [paxos|multipaxos|inbox|ring [MUTANT...]]");
            return ExitCode::from(2);
        }
    };
    let (package, tiers) = (protocol.package, protocol.tiers);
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
