//! Issue 60: a node that is no member campaigns, and a leader that removed itself is proposed
//! to, as inputs of the model (instance `wide_removed`). Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! `removed_walks_reach_a_removed_campaign` walks the model unaimed (`spock walk`, no weights
//! unless `SPOCK_WALK_ARGS` names them, no schedule), then probes `campaign_removed` and
//! `propose_removed` in every state after a node applied its removal, and counts what raft-rs does. The controls are ordinary tests: a member's campaign conforms, and the
//! model and the driver both refuse the new inputs where no node is removed.
mod common;

use std::collections::{BTreeMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;

use harness::{Input, Target, Verdict, Witness};
use raftrs_driver::{Instance, RaftRs};
use serde_json::json;

use common::{Impl, root};

/// The model walked: `$RAFTRS_MODEL`, `wide_removed` unless a triage names another (`wide_conf`).
fn model() -> String {
    std::env::var("RAFTRS_MODEL").unwrap_or_else(|_| MODEL.into())
}
const MODEL: &str = "wide_removed";

static PANIC_AT: Mutex<String> = Mutex::new(String::new());

fn remember_panic_site() {
    std::panic::set_hook(Box::new(|info| {
        let at = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        eprintln!("panicked at {at}");
        if let Ok(mut site) = PANIC_AT.lock() {
            *site = at;
        }
    }));
}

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

/// Unaimed walks of the widened instance. Neither new input is a step of a walk (each changes
/// nothing, and a walk takes only steps that change the state), so the experiment drives each walk
/// on raft-rs, finds the first state where a node applied its removal, and replays the walk
/// strictly with the two inputs probed in every state after it. Prints a `REMOVED-WALK` line per
/// walk (with the raft-rs line that aborted, and whether a removed node came first) and a
/// `REMOVED-SUMMARY` line. `r07-probe-diverges` is raft-rs taking `campaign_removed`, which the
/// model says a correct node ignores; `REMOVED-FAIL` carries every other failure whole.
#[test]
#[ignore = "a hosted experiment: RAFTRS_WALKS, RAFTRS_SEED0, RAFTRS_STEPS"]
fn removed_walks_reach_a_removed_campaign() {
    let walks = env_number("RAFTRS_WALKS", 20);
    let first = env_number("RAFTRS_SEED0", 0);
    let steps = env_number("RAFTRS_STEPS", 60) as u32;
    // The model the walks come from, and the model they are replayed under (the same, unless a
    // triage replays wide_removed's walks, which take none of its new inputs, under wide_conf).
    let walk_model = model();
    let model = std::env::var("RAFTRS_REPLAY_MODEL").unwrap_or_else(|_| walk_model.clone());
    let instance = Instance::of_model(&model).expect("an instance the driver runs");
    let probes: Vec<Input> =
        if model == MODEL && std::env::var("RAFTRS_PROBES").as_deref() != Ok("0") {
            ["n1", "n2", "n3"]
                .iter()
                .flat_map(|n| [input("campaign_removed", n), input("propose_removed", n)])
                .collect()
        } else if std::env::var("RAFTRS_PROBES").as_deref() == Ok("campaign") {
            // Probing mode on a model without the new inputs: a probe of `campaign`.
            ["n1", "n2", "n3"]
                .iter()
                .map(|n| input("campaign", n))
                .collect()
        } else {
            vec![]
        };
    let mut reached: BTreeMap<&str, u64> = BTreeMap::new();
    let mut verdicts: BTreeMap<String, u64> = BTreeMap::new();
    let mut errors = 0;
    remember_panic_site();
    for seed in first..first + walks {
        let inputs = match harness::shrink::walk(&spec(), &walk_model, seed, steps) {
            Ok((inputs, _)) => inputs,
            Err(e) => {
                eprintln!("walk {seed}: spock walk failed: {e}");
                errors += 1;
                continue;
            }
        };
        *reached.entry("walks").or_default() += 1;
        if inputs
            .iter()
            .any(|i| i.action == "State::campaign_removed" || i.action == "State::propose_removed")
        {
            *reached.entry("walks_taking_a_removed_input").or_default() += 1;
        }
        // The inputs alone on raft-rs, no model: the step after which a node is removed, and the
        // step and raft-rs line of a panic.
        let mut driver = Impl(RaftRs::start(instance).expect("start raft-rs"));
        let (mut removed_at, mut panic_at) = (None, None);
        if let Ok(mut site) = PANIC_AT.lock() {
            site.clear();
        }
        for (k, i) in inputs.iter().enumerate() {
            let step = catch_unwind(AssertUnwindSafe(|| {
                let _ = driver.apply(i);
                !driver.0.removed().is_empty()
            }));
            match step {
                Ok(true) if removed_at.is_none() => removed_at = Some(k),
                Ok(_) => {}
                Err(_) => {
                    panic_at = Some((k, PANIC_AT.lock().map(|s| s.clone()).unwrap_or_default()));
                    break;
                }
            }
        }
        if removed_at.is_some() {
            *reached.entry("walks_with_a_removed_node").or_default() += 1;
        }
        let w = Witness {
            action: format!("walk {seed}"),
            inputs,
            probe: None,
        };
        let target = Impl(RaftRs::start(instance).expect("start raft-rs"));
        let probe_from = removed_at.map(|k| k + 1);
        let run = catch_unwind(AssertUnwindSafe(|| {
            harness::replay_probing(
                &spec(),
                &model,
                target,
                &w,
                &probes,
                true,
                &mut HashSet::new(),
                &|k| probe_from.is_some_and(|from| k >= from),
            )
        }));
        let class = match run {
            Err(_) => match &panic_at {
                Some((k, site)) => format!(
                    "panic at {site} (step {k}, {} a removed node)",
                    match removed_at {
                        Some(j) if j <= *k => "after",
                        _ => "without",
                    }
                ),
                None => "panic".to_string(),
            },
            Ok(Err(e)) => {
                errors += 1;
                format!("spock error: {e}")
            }
            Ok(Ok(Verdict::Pass)) => "pass".to_string(),
            Ok(Ok(Verdict::Fail(f)))
                if f.probe && f.trigger.action == "State::campaign_removed" =>
            {
                "r07-probe-diverges".to_string()
            }
            Ok(Ok(Verdict::Fail(f))) => {
                eprintln!("REMOVED-FAIL seed {seed} {}", serde_json::to_string(&json!({"kind": f.kind, "at": f.at, "trigger": f.trigger.action, "probe": f.probe, "whys": f.whys, "fields": f.fields, "differences": f.differences})).unwrap_or_default());
                // The same inputs under wide_conf, which has none of the new inputs: a failure
                // that stays is a failure of the base model and raft-rs, not of the widening.
                if model == MODEL {
                    let base = Impl(RaftRs::start(Instance::Conf).expect("start raft-rs"));
                    let again = catch_unwind(AssertUnwindSafe(|| {
                        harness::replay(
                            &spec(),
                            "wide_conf",
                            base,
                            &w,
                            &[],
                            true,
                            &mut HashSet::new(),
                        )
                    }));
                    let said = match again {
                        Err(_) => "panic".to_string(),
                        Ok(Err(e)) => format!("spock error: {e}"),
                        Ok(Ok(Verdict::Pass)) => "pass".to_string(),
                        Ok(Ok(Verdict::Fail(g))) => format!(
                            "fail {} at {} {:?} {:?}",
                            g.trigger.action, g.at, g.kind, g.whys
                        ),
                        Ok(Ok(other)) => format!("{other}"),
                    };
                    eprintln!("REMOVED-BASE seed {seed} the same inputs under wide_conf: {said}");
                }
                format!(
                    "fail {} at {}{}",
                    f.trigger.action,
                    f.at,
                    if f.probe { " (probe)" } else { "" }
                )
            }
            Ok(Ok(other)) => format!("{other}"),
        };
        eprintln!(
            "REMOVED-WALK seed {seed} steps {} removed_at {removed_at:?} verdict {class}",
            w.inputs.len()
        );
        let key = if removed_at.is_some() {
            format!("removed node: {class}")
        } else {
            format!(
                "no removed node: {}",
                class.split(" at ").next().unwrap_or("")
            )
        };
        *verdicts.entry(key).or_default() += 1;
    }
    eprintln!(
        "REMOVED-SUMMARY {}",
        json!({"model": model, "walks_of": walk_model, "steps": steps, "reached": reached, "verdicts": verdicts, "errors": errors})
    );
    assert_eq!(errors, 0, "walks the experiment could not judge");
}
