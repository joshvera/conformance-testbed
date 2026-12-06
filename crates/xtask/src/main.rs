//! `cargo xtask mutants`: seeds each known Paxos bug into `crates/consensus`, runs the replay
//! test, and prints which bugs the model-generated tests catch. Each file is restored after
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

const MUTANTS: &[Mutant] = &[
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
const TIERS: &[(&str, &str)] = &[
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
];

/// Runs one replay test; true when it passes, so the mutant survives, and the witnesses
/// that failed.
fn replay(test: &str) -> (bool, String) {
    let out = Command::new(env!("CARGO"))
        .args(["test", "--quiet", "-p", "paxos-driver", "--test", "replay"])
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

/// `cargo xtask walk SEEDS STEPS...`: for each mutant, walk length, and witness set
/// (actions only, actions and guards), how many of seeds 1..=SEEDS catch it with
/// random-prefix witnesses, non-strict, and the first that does.
fn walk(seeds: u64, lengths: &[u32]) -> ExitCode {
    let failing = |steps: u32, guards: bool| -> Vec<u64> {
        let out = Command::new(env!("CARGO"))
            .args(["test", "--quiet", "-p", "paxos-driver", "--test", "replay"])
            .args(["--", "--exact", "--nocapture", "every_walk_witness_conforms"])
            .env("WALK_SEEDS", seeds.to_string())
            .env("WALK_STEPS", steps.to_string())
            .env("WALK_GUARDS", if guards { "1" } else { "0" })
            .current_dir(root())
            .output()
            .expect("run cargo test");
        let log = String::from_utf8_lossy(&out.stderr);
        let line = log
            .lines()
            .find_map(|l| l.strip_prefix("failing seeds: ["))
            .unwrap_or_else(|| panic!("the walk tier didn't run:\n{log}"));
        line.split(']')
            .next()
            .unwrap_or_default()
            .split(',')
            .filter_map(|s| s.parse().ok())
            .collect()
    };
    let configs: Vec<(u32, bool)> = [false, true]
        .iter()
        .flat_map(|&g| lengths.iter().map(move |&l| (l, g)))
        .collect();
    for &(steps, guards) in &configs {
        let f = failing(steps, guards);
        if !f.is_empty() {
            eprintln!("steps {steps} guards {guards}: seeds {f:?} fail without mutants");
            return ExitCode::FAILURE;
        }
    }
    let heads: Vec<String> = configs
        .iter()
        .map(|(l, g)| format!("{} L={l}", if *g { "guards" } else { "actions" }))
        .collect();
    println!("seeds of 1..={seeds} that catch each mutant (first catching seed)");
    println!("| mutant | {} |", heads.join(" | "));
    println!("|---|{}", "---|".repeat(configs.len()));
    for m in MUTANTS {
        let path = root().join(m.file);
        let original = std::fs::read_to_string(&path).expect("read the file to mutate");
        let _restore = Restore {
            path: path.clone(),
            original: original.clone(),
        };
        std::fs::write(&path, original.replace(m.from, m.to)).expect("write the mutant");
        let cells: Vec<String> = configs
            .iter()
            .map(|&(steps, guards)| {
                let f = failing(steps, guards);
                match f.first() {
                    Some(first) => format!("{}/{seeds} ({first})", f.len()),
                    None => format!("0/{seeds}"),
                }
            })
            .collect();
        println!("| {} | {} |", m.name, cells.join(" | "));
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("mutants") => {}
        Some("walk") => {
            let seeds = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20);
            let lengths: Vec<u32> = args[2.min(args.len())..]
                .iter()
                .filter_map(|s| s.parse().ok())
                .collect();
            return walk(seeds, if lengths.is_empty() { &[8] } else { &lengths });
        }
        _ => {
            eprintln!("usage: cargo xtask mutants | cargo xtask walk [SEEDS] [STEPS...]");
            return ExitCode::from(2);
        }
    }
    for (_, test) in TIERS {
        if !replay(test).0 {
            eprintln!("{test} fails without mutants; fix that first");
            return ExitCode::FAILURE;
        }
    }
    let names: Vec<&str> = TIERS.iter().map(|(name, _)| *name).collect();
    println!("| mutant | bug | {} |", names.join(" | "));
    println!("|---|---|{}", "---|".repeat(TIERS.len()));
    let mut caught = vec![0; TIERS.len()];
    for m in MUTANTS {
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
        for (i, (_, test)) in TIERS.iter().enumerate() {
            let (survived, by) = replay(test);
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
    for ((name, _), n) in TIERS.iter().zip(caught) {
        println!("{name}: {n} of {} mutants caught", MUTANTS.len());
    }
    ExitCode::SUCCESS
}
