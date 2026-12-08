//! Aimed walks: hand-written input sequences for named raft-rs mutants
//! (eval/raftrs/aimed/README.md). Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! `AIMED=resolve` reads `eval/raftrs/aimed/cases.json`, turns each `deliver`/`drop` selector
//! into the one message of the driver's network it names, replays the result strictly
//! against the case's model, and writes `eval/raftrs/aimed/resolved.json`. Run it on clean
//! code: every case must pass there.
//!
//! `AIMED=check` replays `resolved.json` (`$AIMED_IDS` narrows it to cases aimed at those
//! mutants) and prints one `AIMED <case> <verdict>` line per case, for `aimed.py`.

mod common;

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Input, Target, Verdict, Witness};
use raftrs_driver::{Instance, RaftRs};
use serde_json::{Value, json};

use common::{Impl, probes, root};

fn dir() -> PathBuf {
    root().join("eval/raftrs/aimed")
}

fn spec() -> PathBuf {
    root().join("specs/raftrs/raftrs.spock")
}

fn start(model: &str) -> Impl {
    let i = Instance::of_model(model).expect("an instance the driver runs");
    Impl(RaftRs::start(i).expect("start raft-rs"))
}

/// The one message of `observed`'s network whose fields include every field of `sel`.
fn pick(observed: &Value, sel: &Value) -> Result<Value, String> {
    let net = observed["net"].as_array().cloned().unwrap_or_default();
    let want = sel.as_object().ok_or("a selector is an object")?;
    let hits: Vec<Value> = net
        .into_iter()
        .filter(|m| want.iter().all(|(k, v)| &m[k] == v))
        .collect();
    match hits.len() {
        1 => Ok(hits[0].clone()),
        0 => Err(format!("no message matches {sel}")),
        k => Err(format!("{k} messages match {sel}: {hits:?}")),
    }
}

/// A case's steps as inputs, resolved against the driver as it runs them.
fn resolve(model: &str, steps: &[Value]) -> Result<Vec<Input>, String> {
    let mut t = start(model);
    let mut out = vec![];
    for (i, s) in steps.iter().enumerate() {
        let input = match (s.get("deliver"), s.get("drop")) {
            (Some(sel), _) | (_, Some(sel)) => {
                let action = if s.get("deliver").is_some() {
                    "State::deliver"
                } else {
                    "State::drop"
                };
                let m = pick(&t.observe().map_err(|e| e.0)?, sel)
                    .map_err(|e| format!("step {i}: {e}"))?;
                Input {
                    action: action.into(),
                    args: json!([m]),
                }
            }
            _ => Input {
                action: format!(
                    "State::{}",
                    s["action"].as_str().ok_or(format!("step {i}: no action"))?
                ),
                args: s["args"].clone(),
            },
        };
        match t.apply(&input).map_err(|e| format!("step {i}: {}", e.0))? {
            harness::Applied::Took => {}
            other => return Err(format!("step {i} ({input:?}): {other:?}")),
        }
        if std::env::var("AIMED_TRACE").as_deref() == Ok("1") {
            eprintln!(
                "  {i} {} {}",
                input.action,
                summary(&t.observe().map_err(|e| e.0)?)
            );
        }
        out.push(input);
    }
    Ok(out)
}

/// The case's verdict, strictly and with every probe in every state unless `with_probes` is
/// off; an error (the driver failed, or spock did) as `Err`.
/// Each node's role, term, leader, commit and last index, and the network's messages.
fn summary(o: &Value) -> String {
    let mut s = String::new();
    if let Some(nodes) = o["node"].as_object() {
        for (n, r) in nodes {
            s += &format!(
                "{n}:{}/t{}/L{}/c{}/len{}/pc{} ",
                r["role"].as_str().unwrap_or("?"),
                r["term"],
                r["leader"],
                r["commit"],
                r["log"].as_array().map_or(0, |l| l.len()),
                r["pending_conf"]
            );
        }
    }
    let net: Vec<String> = o["net"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            format!(
                "{}:{}>{}:t{}:i{}:c{}",
                m["kind"].as_str().unwrap_or("?"),
                m["from"],
                m["to"],
                m["term"],
                m["index"],
                m["commit"]
            )
        })
        .collect();
    s + &format!("| {}", net.join(" "))
}

fn replay(model: &str, inputs: &[Input], with_probes: bool) -> Result<Verdict, String> {
    let w = Witness {
        action: "aimed".into(),
        inputs: inputs.to_vec(),
        probe: None,
    };
    let ps = if with_probes { probes(model) } else { vec![] };
    let mut seen = HashSet::new();
    harness::replay(&spec(), model, start(model), &w, &ps, true, &mut seen)
        .map_err(|e| format!("{e:?}"))
}

fn inputs_of(v: &Value) -> Vec<Input> {
    v.as_array()
        .expect("inputs")
        .iter()
        .map(|i| Input {
            action: i["action"].as_str().expect("action").into(),
            args: i["args"].clone(),
        })
        .collect()
}

fn read(name: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
#[ignore = "aimed walks: run with AIMED=resolve|check (eval/raftrs/aimed.py)"]
fn aimed() {
    let mode = std::env::var("AIMED").unwrap_or_default();
    let probes_on = std::env::var("AIMED_PROBES").as_deref() != Ok("0");
    match mode.as_str() {
        "resolve" => {
            let mut out = vec![];
            let mut bad = vec![];
            for c in read("cases.json") {
                let name = c["name"].as_str().unwrap_or("?").to_string();
                let model = c["model"].as_str().expect("a model").to_string();
                let steps = c["steps"].as_array().cloned().unwrap_or_default();
                match resolve(&model, &steps) {
                    Err(e) => {
                        eprintln!("AIMED {name} unresolved: {e}");
                        bad.push(name);
                    }
                    Ok(inputs) => {
                        match replay(&model, &inputs, probes_on) {
                            Ok(Verdict::Pass) => eprintln!("AIMED {name} clean pass"),
                            Ok(v) => {
                                eprintln!("AIMED {name} clean {v}");
                                bad.push(name.clone());
                            }
                            Err(e) => {
                                eprintln!("AIMED {name} clean error {e}");
                                bad.push(name.clone());
                            }
                        }
                        out.push(json!({"name": name, "model": model, "targets": c["targets"], "inputs": inputs}));
                    }
                }
            }
            std::fs::write(
                dir().join("resolved.json"),
                serde_json::to_string_pretty(&out).unwrap() + "\n",
            )
            .expect("write resolved.json");
            assert!(
                bad.is_empty(),
                "cases that do not pass on clean code: {bad:?}"
            );
        }
        "check" => {
            let ids: Option<Vec<String>> = std::env::var("AIMED_IDS")
                .ok()
                .map(|s| s.split(',').map(String::from).collect());
            for c in read("resolved.json") {
                let targets: Vec<String> = c["targets"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| t.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(ids) = &ids
                    && !targets.iter().any(|t| ids.contains(t))
                {
                    continue;
                }
                let model = c["model"].as_str().expect("a model");
                let inputs = inputs_of(&c["inputs"]);
                let name = c["name"].as_str().unwrap_or("?");
                // A panic in raft-rs (an overflow, an assertion) is a crash: a kill.
                match std::panic::catch_unwind(|| replay(model, &inputs, probes_on)) {
                    Ok(Ok(v)) => println!("AIMED {name} {}", v.to_string().replace('\n', " ")),
                    Ok(Err(e)) => println!("AIMED {name} error {}", e.replace('\n', " ")),
                    Err(_) => println!("AIMED {name} crashed"),
                }
            }
        }
        other => panic!("AIMED={other:?}: want resolve or check"),
    }
}
