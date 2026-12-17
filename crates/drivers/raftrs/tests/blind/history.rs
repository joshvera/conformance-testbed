//! All-taken cases bypass Watch. Only the Spock journal matches tickets.
use super::{Applied, Impl, Input, Instance, RaftRs, Run, Target, Value, json, root};
use raftrs_driver::generated::Driver;
use std::{env, fs, path::PathBuf};

// One allocator across every node of one fresh driver. Zero encodes empty.
fn fresh(next: &mut u16) -> u8 {
    let id = u8::try_from(*next).expect("unique read contexts exhausted");
    *next += 1;
    id
}

#[test]
#[should_panic(expected = "unique read contexts exhausted")]
fn history_rejects_context_wraparound() {
    let mut next = 1;
    for id in 1..=255 {
        assert_eq!(fresh(&mut next), id);
    }
    fresh(&mut next);
}

fn taken(case: &Value) -> Vec<Input> {
    assert_eq!(case["family"], "history");
    assert_eq!(case["drivable"], true);
    assert!(matches!(
        case["model"].as_str(),
        Some("hist_restart" | "hist_bounded" | "flat_final")
    ));
    case["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            assert_eq!(row["expect"], "taken");
            Input {
                action: row["action"].as_str().unwrap().into(),
                args: row["args"].clone(),
            }
        })
        .collect()
}

#[test]
#[should_panic(expected = "taken")]
fn history_rejects_refusal() {
    taken(
        &json!({"family":"history","model":"hist_restart","drivable":true,
                  "inputs":[{"action":"State::restart","args":["n1"],"expect":"refused"}]}),
    );
}

fn observe(name: &str, inputs: Vec<Input>, unique: bool) {
    let mut driver = Impl(RaftRs::start(Instance::of_model("wide_restart").unwrap()).unwrap());
    let mut run = Run::new(&driver.observe().unwrap());
    let mut next = 1;
    for mut i in inputs {
        if i.action == "State::read" {
            u8::try_from(i.args[1].as_i64().unwrap()).expect("invalid context");
            if unique {
                i.args[1] = json!(fresh(&mut next));
            }
        }
        match driver.apply(&i).unwrap() {
            Applied::Took => run.step_ops(&i, &driver.observe().unwrap(), driver.ops()),
            other => panic!("invalid history prefix at {}: {other:?}", run.len()),
        }
    }
    if !unique {
        let spec = root().join("specs/raftrs/raftrs.spock");
        assert_eq!(
            harness::check(&spec, "wide_restart", &run).unwrap(),
            harness::Verdict::Pass
        );
    }
    let path = PathBuf::from(env::var_os("HISTORY_OUT").unwrap()).join(format!("{name}.jsonl"));
    fs::write(path, run.jsonl()).unwrap();
}

#[test]
#[ignore = "hosted history replay"]
fn history_observations() {
    let unique = env::var_os("RAFTRS_UNIQUE_CTX").is_some();
    if let Some(dir) = env::var_os("RAFTRS_CASES") {
        let mut total = 0;
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "json") || path.ends_with("goals.json") {
                continue;
            }
            let case: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            observe(
                path.file_stem().unwrap().to_str().unwrap(),
                taken(&case),
                unique,
            );
            total += 1;
        }
        assert!(total > 0);
        return;
    }
    for name in ["control_r01", "control_r01_green", "control_r01_high"] {
        let path = root()
            .join("eval/raftrs/blind")
            .join(format!("{name}.jsonl"));
        let inputs = fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                Input {
                    action: row["action"].as_str().unwrap().into(),
                    args: row["args"].clone(),
                }
            })
            .collect();
        observe(if unique { "unique" } else { name }, inputs, unique);
        if unique {
            break;
        }
    }
}

// Compact observations for the historical matrix. No ticket matching or
// floor calculation here. Leadership boundaries invalidate even quiet books.
pub(super) fn sample(out: &mut Vec<Value>, i: &Input, before: &super::Nodes, after: &super::Nodes) {
    use super::{Raft, Role};
    for (node, a) in after {
        let b = &before[node];
        let n = super::name(node);
        if b.role == Role::Leader && (b.term != a.term || a.role != Role::Leader) {
            out.push(json!({"clear": n}));
        }
        if a.role != Role::Leader {
            continue;
        }
        let held = |r: &Raft| r.read_queue.len() + r.postponed.len() + r.reads.len();
        let accepted = i.action == "State::read" && i.args[0] == n && held(a) == held(b) + 1;
        if !accepted && b.handed == a.handed {
            continue;
        }
        let newest = after
            .values()
            .filter(|r| r.role == Role::Leader)
            .map(|r| r.term)
            .max()
            .unwrap();
        let commits: Vec<_> = before.values().map(|r| r.commit).collect();
        let start = usize::try_from(b.handed).unwrap();
        let end = usize::try_from(a.handed).unwrap();
        out.push(
            json!({"node":n, "term":a.term, "newest":newest, "commits":commits,
            "ctx":accepted.then(|| &i.args[1]), "seen":b.reads.len(), "start":start,
            "answers":&a.reads[start..end]}),
        );
    }
}
