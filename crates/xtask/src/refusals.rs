//! `cargo xtask refusals`: the refusals testbed's mutants and metrics
//! (spock-testgen/refusals-testbed-design.md, §3, §5 and §6).
//!
//! Runs the lossy driver's `refusals` test on the correct implementation and on each mutant
//! of `LOSSY_MUTANTS`, each writing `target/refusals/<name>.jsonl`, then folds the records:
//! bugs caught per class, false blames at P0 and P1, inconclusive rates, agreement where the
//! static rule claims exact, cost, and the decision rule for RFD0017 Q3.

use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, ExitCode};

use serde_json::Value;

use super::{Mutant, Restore, root};

const PAXOS: &str = "crates/consensus/src/paxos.rs";
const LOSSY: &str = "crates/consensus/src/lossy.rs";

/// Refusal bugs: each refuses only inputs a probe tries, never (by design) a witness step.
const LOSSY_MUTANTS: &[(&str, Mutant)] = &[
    (
        "R1 G untouched (phase1a)",
        Mutant {
            name: "send-1a-once",
            bug: "the network refuses to send a prepare for a ballot already sent",
            file: LOSSY,
            from: "self.sent_1a.insert(b);",
            to: "if !self.sent_1a.insert(b) {\n            return Err(format!(\"1a {b} was already sent\"));\n        }",
        },
    ),
    (
        "R2 G untouched (phase2a)",
        Mutant {
            name: "refuse-safe-value",
            bug: "a leader refuses to propose once a quorum member voted, even the safe value",
            file: PAXOS,
            from: "Some(top) => voted",
            to: "Some(top) => false && voted",
        },
    ),
    (
        "R3 G touched, disable-only (phase2b)",
        Mutant {
            name: "vote-needs-promise",
            bug: "an acceptor votes only in the ballot it last joined (!= for <)",
            file: PAXOS,
            from: "if accept.bal < self.max_bal {",
            to: "if accept.bal != self.max_bal {",
        },
    ),
    (
        "R4 G touched, both directions (phase1b)",
        Mutant {
            name: "refuse-skipped-ballot",
            bug: "an acceptor refuses a prepare that skips a ballot",
            file: PAXOS,
            from: "if bal <= self.max_bal {",
            to: "if bal <= self.max_bal || bal > self.max_bal + 1 {",
        },
    ),
    (
        "R5 after an enabling hidden step",
        Mutant {
            name: "refuse-resent-prepare",
            bug: "the network refuses to deliver a prepare it resent",
            file: LOSSY,
            from: "if !self.inflight_1a.contains(&b) {",
            to: "if !self.inflight_1a.contains(&b) || self.resent.contains(&b) {",
        },
    ),
];

const ARMS: &[(&str, &str)] = &[
    ("a0", "A0 truth"),
    ("a1", "A1 naive"),
    ("a2", "A2 raw enabled"),
    ("a2d", "A2d direct"),
    ("a3", "A3 closure"),
    ("a4", "A4 static"),
    ("a4_f1", "A4 with F1"),
    ("a5", "A5 lints"),
];

const MODELS: &[&str] = &["lossy", "lossy_retransmit"];

/// B1 to B3: the correct implementation under each policy.
const BENIGN: &[(&str, &str)] = &[
    ("B1", "Witness"),
    ("B2", "LoseAfterDeliver"),
    ("B3", "LoseTwoAEagerly"),
];

fn run_test(name: &str) -> bool {
    let out = Command::new(env!("CARGO"))
        .args([
            "test",
            "--quiet",
            "-p",
            "lossy-driver",
            "--test",
            "refusals",
        ])
        .args(["--", "--nocapture"])
        .env("REFUSALS_MUTANT", name)
        .current_dir(root())
        .output()
        .expect("run cargo test");
    eprint!("{}", String::from_utf8_lossy(&out.stderr));
    out.status.success()
}

fn load(name: &str) -> Vec<Value> {
    let path = root().join("target/refusals").join(format!("{name}.jsonl"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}; run without --fold", path.display()))
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON record"))
        .collect()
}

fn is(r: &Value, arm: &str, verdict: &str) -> bool {
    r[arm] == verdict
}

fn pct(n: usize, of: usize) -> String {
    if of == 0 {
        "-".into()
    } else {
        format!("{:.0}%", 100.0 * n as f64 / of as f64)
    }
}

pub fn main() -> ExitCode {
    let fold_only = std::env::args().any(|a| a == "--fold");
    let names: Vec<&str> = std::iter::once("correct")
        .chain(LOSSY_MUTANTS.iter().map(|(_, m)| m.name))
        .collect();
    if !fold_only {
        if !run_test("correct") {
            eprintln!("the refusals test fails on the correct implementation; fix that first");
            return ExitCode::FAILURE;
        }
        for (_, m) in LOSSY_MUTANTS {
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
            run_test(m.name);
        }
    }
    let records: BTreeMap<&str, Vec<Value>> = names.iter().map(|n| (*n, load(n))).collect();
    let refusals = |name: &str, model: &str| -> Vec<&Value> {
        records[name]
            .iter()
            .filter(|r| r["kind"] == "refusal" && r["model"] == model)
            .collect()
    };

    // Caught: an arm fails a probe the truth fails.
    println!("## Refusal bugs caught (probes where the arm fails and A0 fails)\n");
    println!(
        "| mutant | class | model | {} | witness step refused |",
        ARMS.iter().map(|(_, n)| *n).collect::<Vec<_>>().join(" | ")
    );
    println!("|---|---|---|{}---|", "---|".repeat(ARMS.len()));
    // caught[model][arm] = mutants caught, and at P0 only.
    let mut caught: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    let mut caught_p0: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for (class, m) in LOSSY_MUTANTS {
        for model in MODELS {
            let rs = refusals(m.name, model);
            let mut cells = vec![];
            for (arm, _) in ARMS {
                let hit: Vec<_> = rs
                    .iter()
                    .filter(|r| is(r, "a0", "fail") && is(r, arm, "fail"))
                    .collect();
                let p0 = hit.iter().filter(|r| r["point"] == "P0").count();
                if !hit.is_empty() {
                    caught.entry((model, arm)).or_default().insert(m.name);
                }
                if p0 > 0 {
                    caught_p0.entry((model, arm)).or_default().insert(m.name);
                }
                cells.push(if hit.is_empty() {
                    "missed".to_string()
                } else {
                    format!("caught ({} P0, {} P1)", p0, hit.len() - p0)
                });
            }
            let refused: BTreeSet<String> = records[m.name]
                .iter()
                .filter(|r| r["kind"] == "witness step refused" && r["model"] == *model)
                .map(|r| {
                    format!(
                        "{} ({})",
                        r["input"]["action"].as_str().unwrap_or(""),
                        r["policy"].as_str().unwrap_or("")
                    )
                })
                .collect();
            println!(
                "| {} | {class} | {model} | {} | {} |",
                m.name,
                cells.join(" | "),
                if refused.is_empty() {
                    "no".to_string()
                } else {
                    refused.into_iter().collect::<Vec<_>>().join(", ")
                }
            );
        }
    }
    println!();
    for model in MODELS {
        let line: Vec<String> = ARMS
            .iter()
            .map(|(arm, name)| {
                format!(
                    "{name} {}",
                    caught.get(&(*model, *arm)).map_or(0, BTreeSet::len)
                )
            })
            .collect();
        println!(
            "{model}: mutants caught of {}: {}",
            LOSSY_MUTANTS.len(),
            line.join(", ")
        );
    }

    // False blames: an arm fails where the truth passes.
    println!("\n## False blames (arm fails, A0 passes), P0 / P1\n");
    println!(
        "| run | model | refusals | {} |",
        ARMS[1..]
            .iter()
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(" | ")
    );
    println!("|---|---|---|{}", "---|".repeat(ARMS.len() - 1));
    let mut fb: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
    let blame_rows: Vec<(String, &str, Option<&str>)> = BENIGN
        .iter()
        .map(|(b, policy)| (format!("{b} correct, {policy}"), "correct", Some(*policy)))
        .chain(
            LOSSY_MUTANTS
                .iter()
                .map(|(_, m)| (format!("{} (all policies)", m.name), m.name, None)),
        )
        .collect();
    for (label, name, policy) in &blame_rows {
        for model in MODELS {
            let rs: Vec<_> = refusals(name, model)
                .into_iter()
                .filter(|r| policy.is_none_or(|p| r["policy"] == p))
                .collect();
            let mut cells = vec![];
            for (arm, _) in &ARMS[1..] {
                let count = |pt: &str| {
                    rs.iter()
                        .filter(|r| r["point"] == pt && is(r, "a0", "pass") && is(r, arm, "fail"))
                        .count()
                };
                let (p0, p1) = (count("P0"), count("P1"));
                if *name == "correct" {
                    *fb.entry((model, arm, "P0")).or_default() += p0;
                    *fb.entry((model, arm, "P1")).or_default() += p1;
                }
                cells.push(format!("{p0} / {p1}"));
            }
            println!(
                "| {label} | {model} | {} | {} |",
                rs.len(),
                cells.join(" | ")
            );
        }
    }

    // Inconclusive rate, over distinct refused probes of every run.
    println!("\n## Inconclusive rate (distinct refused probes, all runs)\n");
    println!("| model | distinct refusals | A3 closure | A4 static | A4 with F1 |");
    println!("|---|---|---|---|---|");
    let mut decided: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for model in MODELS {
        let mut distinct: BTreeMap<String, &Value> = BTreeMap::new();
        for name in &names {
            for r in refusals(name, model) {
                distinct.insert(format!("{name}|{}", r["key"]), r);
            }
        }
        let n = distinct.len();
        let inc = |arm: &str| {
            distinct
                .values()
                .filter(|r| is(r, arm, "inconclusive"))
                .count()
        };
        decided.insert(model, (n - inc("a4"), n));
        println!(
            "| {model} | {n} | {} | {} | {} |",
            pct(inc("a3"), n),
            pct(inc("a4"), n),
            pct(inc("a4_f1"), n)
        );
    }

    // Agreement where the static rule claims exact.
    println!("\n## Agreement where A4 claims exact (records, all runs)\n");
    println!("| model | A4 exact | = A0 | = A3 | A4-F1 exact | F1 = A0 |");
    println!("|---|---|---|---|---|---|");
    let mut disagree: BTreeMap<&str, usize> = BTreeMap::new();
    for model in MODELS {
        let rs: Vec<_> = names.iter().flat_map(|n| refusals(n, model)).collect();
        let exact: Vec<_> = rs.iter().filter(|r| r["a4_exact"] == true).collect();
        let eq = |arm: &str| exact.iter().filter(|r| r["a4"] == r[arm]).count();
        let f1: Vec<_> = rs.iter().filter(|r| r["a4_f1_exact"] == true).collect();
        let f1_eq = f1.iter().filter(|r| r["a4_f1"] == r["a0"]).count();
        disagree.insert(model, (exact.len() - eq("a0")) + (exact.len() - eq("a3")));
        println!(
            "| {model} | {} | {} | {} | {} | {} |",
            exact.len(),
            eq("a0"),
            eq("a3"),
            f1.len(),
            f1_eq
        );
    }

    // Cost, summed over configurations of every run.
    println!("\n## Cost (spock trace calls / seconds, summed over runs)\n");
    println!(
        "| model | {} | largest closure |",
        ARMS[..ARMS.len() - 1]
            .iter()
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(" | ")
    );
    println!("|---|{}---|", "---|".repeat(ARMS.len() - 1));
    let mut cost: BTreeMap<(&str, &str), (u64, f64)> = BTreeMap::new();
    for model in MODELS {
        let mut largest = 0;
        for name in &names {
            for r in records[name]
                .iter()
                .filter(|r| r["kind"] == "cost" && r["model"] == *model)
            {
                largest = largest.max(r["largest_closure"].as_u64().unwrap_or(0));
                for (arm, _) in ARMS {
                    let c = &r["cost"][arm];
                    let e = cost.entry((model, arm)).or_default();
                    e.0 += c["calls"].as_u64().unwrap_or(0);
                    e.1 += c["secs"].as_f64().unwrap_or(0.0);
                }
            }
        }
        let cells: Vec<String> = ARMS[..ARMS.len() - 1]
            .iter()
            .map(|(arm, _)| {
                let (c, s) = cost[&(*model, *arm)];
                format!("{c} / {s:.1}")
            })
            .collect();
        println!("| {model} | {} | {largest} |", cells.join(" | "));
    }
    println!("\nA2 has no CLI: its calls are A1's. A5 runs nothing.");

    // A5's lints, scored against `--cover guards`.
    println!("\n## A5 lints\n");
    for r in records["correct"].iter().filter(|r| r["kind"] == "lints") {
        println!(
            "{}: {} warnings {}; --cover guards reaches {}",
            r["model"].as_str().unwrap_or(""),
            r["warnings"].as_array().map_or(0, Vec::len),
            r["warnings"],
            r["guards_reached"]
        );
    }

    // The decision rule (§6).
    println!("\n## Decision rule for RFD0017 Q3\n");
    let mut ship_a = true;
    for model in MODELS {
        let a4_fb: usize = ["P0", "P1"].iter().map(|p| fb[&(*model, "a4", *p)]).sum();
        let c1 = a4_fb == 0 && disagree[model] == 0;
        let a3 = caught.get(&(*model, "a3")).cloned().unwrap_or_default();
        let a4 = caught.get(&(*model, "a4")).cloned().unwrap_or_default();
        let (a3_cost, a4_cost) = (cost[&(*model, "a3")].0, cost[&(*model, "a4")].0);
        let beyond: Vec<_> = a4.difference(&a3).collect();
        let c2 = !beyond.is_empty() || (a4.is_superset(&a3) && a4_cost * 2 <= a3_cost);
        // The emulated closure pays a call per closure state; an engine `enabled` over the
        // closure would pay one per probe, as A1 does.
        let engine = cost[&(*model, "a1")].0;
        let c2_engine = !beyond.is_empty() || (a4.is_superset(&a3) && a4_cost * 2 <= engine);
        let (d, n) = decided[model];
        let c3 = d * 4 >= n;
        println!(
            "{model}: (1) A4 false blames on B1-B3 {a4_fb}, disagreements where exact {} -> {}; \
             (2) A4 catches {a4:?}, A3 catches {a3:?}, beyond A3 {beyond:?}, cost {a4_cost} vs \
             {a3_cost} calls -> {} (with an engine closure at A1's {engine} calls: {}); (3) A4 \
             decides {d} of {n} ({}) -> {}",
            disagree[model],
            if c1 { "holds" } else { "fails" },
            if c2 { "holds" } else { "fails" },
            if c2_engine { "holds" } else { "fails" },
            pct(d, n),
            if c3 { "holds" } else { "fails" },
        );
        ship_a &= c1 && c2 && c3;
    }
    println!(
        "\nVerdict: {}",
        if ship_a {
            "Q3(a), strict-under-hidden with the static pass"
        } else {
            "Q3(b), lints first; serve strict-under-hidden dynamically (A3, or A2d at P0)"
        }
    );
    // Side results.
    for model in MODELS {
        let a0 = caught_p0.get(&(*model, "a0")).map_or(0, BTreeSet::len);
        let a3 = caught_p0.get(&(*model, "a3")).map_or(0, BTreeSet::len);
        let a3_fb: usize = ["P0", "P1"].iter().map(|p| fb[&(*model, "a3", *p)]).sum();
        let a1_fb: usize = ["P0", "P1"].iter().map(|p| fb[&(*model, "a1", *p)]).sum();
        println!(
            "{model}: A3 false blames {a3_fb}, catches {a3} of A0's {a0} mutants at P0{}; A1 \
             false blames {a1_fb}{}",
            if a3_fb == 0 && a3 * 2 <= a0 {
                " (loses half or more: report the count before the closure beside it)"
            } else {
                ""
            },
            if a1_fb == 0 {
                " (strict_allowed too cautious)"
            } else {
                ""
            }
        );
    }
    ExitCode::SUCCESS
}
