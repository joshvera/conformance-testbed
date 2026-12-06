//! `cargo xtask mutants [paxos|multipaxos]`: seeds each known bug of a protocol into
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
        from: "if !notices.contains(&s) {",
        to: "if !notices.contains(&s) || s > 1 {",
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
    ("+ values, strict", "every_value_witness_conforms_strictly"),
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

fn main() -> ExitCode {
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
        _ => {
            eprintln!("usage: [TIERS=test,...] cargo xtask mutants [paxos|multipaxos [MUTANT...]]");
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
