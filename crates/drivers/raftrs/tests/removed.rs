//! Issue 60: a node that is no member campaigns, and a leader that removed itself is proposed
//! to, as inputs of the model (instance `wide_removed`). Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! `removed_walks_reach_a_removed_campaign` walks the model unaimed (`spock walk`, no weights
//! unless `SPOCK_WALK_ARGS` names them, no schedule) and counts what the walks reach and what
//! raft-rs does there. The controls are ordinary tests: a member's campaign conforms, and the
//! model and the driver both refuse the new inputs where no node is removed.
mod common;

use std::collections::{BTreeMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use harness::{Input, Verdict, Witness};
use raftrs_driver::{Instance, RaftRs};
use serde_json::json;

use common::{Impl, root};

const MODEL: &str = "wide_removed";

fn spec() -> PathBuf {
    root().join("specs/raftrs/raftrs.spock")
}

fn input(action: &str, n: &str) -> Input {
    Input {
        action: format!("State::{action}"),
        args: json!([n]),
    }
}

fn env_number(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn replay(inputs: Vec<Input>, probes: &[Input]) -> Verdict {
    let w = Witness {
        action: "removed".into(),
        inputs,
        probe: None,
    };
    let target = Impl(RaftRs::start(Instance::Removed).expect("start raft-rs"));
    harness::replay(
        &spec(),
        MODEL,
        target,
        &w,
        probes,
        true,
        &mut HashSet::new(),
    )
    .expect("spock")
}

/// Control: a campaign by a member of the widened instance is the same step as in every other
/// instance, and conforms.
#[test]
fn a_members_campaign_conforms() {
    let verdict = replay(vec![input("campaign", "n1")], &[]);
    assert!(matches!(verdict, Verdict::Pass), "{verdict}");
}

/// Control (refusal): with every node a member and no leader, the model has no step for the new
/// inputs, and the driver refuses them, so a strict probe of each agrees.
#[test]
fn the_new_inputs_are_refused_where_no_node_is_removed() {
    let probes: Vec<Input> = ["n1", "n2", "n3"]
        .iter()
        .flat_map(|n| [input("campaign_removed", n), input("propose_removed", n)])
        .collect();
    let verdict = replay(vec![], &probes);
    assert!(matches!(verdict, Verdict::Pass), "{verdict}");
    // The same probes after a node won: a leader is no removed leader, a member is no removed node.
    let verdict = replay(vec![input("campaign", "n1")], &probes);
    assert!(matches!(verdict, Verdict::Pass), "{verdict}");
}

/// Unaimed walks of the widened instance. Prints one `REMOVED-WALK` line per walk and a
/// `REMOVED-SUMMARY` line: how many walks asked a removed node to campaign (a step the model
/// takes only for a node that is no member and does not lead), how many asked a removed leader
/// to take a proposal, and how raft-rs answered. A panic is raft-rs aborting (R-07), a failed
/// verdict is a difference between raft-rs and the model, a passing one is raft-rs ignoring the
/// input as the model says.
#[test]
#[ignore = "a hosted experiment: RAFTRS_WALKS, RAFTRS_SEED0, RAFTRS_STEPS"]
fn removed_walks_reach_a_removed_campaign() {
    let walks = env_number("RAFTRS_WALKS", 20);
    let first = env_number("RAFTRS_SEED0", 0);
    let steps = env_number("RAFTRS_STEPS", 60) as u32;
    let mut reached: BTreeMap<&str, u64> = BTreeMap::new();
    let mut verdicts: BTreeMap<String, u64> = BTreeMap::new();
    let mut errors = 0;
    for seed in first..first + walks {
        let inputs = match harness::shrink::walk(&spec(), MODEL, seed, steps) {
            Ok((inputs, _)) => inputs,
            Err(e) => {
                eprintln!("walk {seed}: spock walk failed: {e}");
                errors += 1;
                continue;
            }
        };
        let count = |action: &str| {
            inputs
                .iter()
                .filter(|i| i.action == format!("State::{action}"))
                .count()
        };
        let (campaigns, proposals) = (count("campaign_removed"), count("propose_removed"));
        *reached.entry("walks").or_default() += 1;
        if campaigns > 0 {
            *reached.entry("walks_with_removed_campaign").or_default() += 1;
        }
        if proposals > 0 {
            *reached.entry("walks_with_removed_proposal").or_default() += 1;
        }
        let w = Witness {
            action: format!("walk {seed}"),
            inputs,
            probe: None,
        };
        let target = Impl(RaftRs::start(Instance::Removed).expect("start raft-rs"));
        let run = catch_unwind(AssertUnwindSafe(|| {
            harness::replay(&spec(), MODEL, target, &w, &[], true, &mut HashSet::new())
        }));
        let class = match run {
            Err(_) => "panic".to_string(),
            Ok(Err(e)) => {
                errors += 1;
                format!("spock error: {e}")
            }
            Ok(Ok(Verdict::Pass)) => "pass".to_string(),
            Ok(Ok(Verdict::Fail(f))) => format!("fail {} at {}", f.trigger.action, f.at),
            Ok(Ok(other)) => format!("{other}"),
        };
        eprintln!(
            "REMOVED-WALK seed {seed} steps {} campaign_removed {campaigns} propose_removed {proposals} verdict {class}",
            w.inputs.len()
        );
        let key = if campaigns + proposals == 0 {
            format!(
                "no removed input: {}",
                class.split(' ').next().unwrap_or("")
            )
        } else {
            class
        };
        *verdicts.entry(key).or_default() += 1;
    }
    eprintln!(
        "REMOVED-SUMMARY {}",
        json!({"model": MODEL, "steps": steps, "reached": reached, "verdicts": verdicts, "errors": errors})
    );
    assert_eq!(errors, 0, "walks the experiment could not judge");
}
