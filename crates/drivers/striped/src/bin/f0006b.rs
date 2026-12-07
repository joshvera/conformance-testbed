//! F0006 stage 1b. Usage: `f0006b CASES OUT SEEDS RERUN [BUG ...]`, with `SPOCK_BIN` the
//! prototype spock and the crate built with `--features cap8`. CASES is
//! `spock check specs/bank/bank_cap8.spock --model four_accounts --cover guards --cases`.
//!
//! Arms, per seed and `k` in {2, 4} (spock's F0006, Stage 1b):
//! - A: walks of 24 inputs in lanes, then 41 probes.
//! - B: guard cases (with per-key copies) grouped on disjoint keys, prefixes in lanes, last
//!   inputs after the barrier, then probes; further groups on fresh stores until the next
//!   would pass 24 lane inputs; last inputs and probes share 41 sequential calls.
//! - C: one guard case in lane 1, walks on the other keys in the other lanes (24 lane
//!   inputs in all), its last input after the barrier, then probes (41 in all).
//! Each run records the trace verdict, misses and the store's assertions apart. Writes
//! OUT/rows.json.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use striped_driver::generated::Action;
use striped_driver::store::Bug;
use striped_driver::{Delays, GuardCase, Mixed, Rng, keys, rename, run_mixed, walks};

const MODEL: &str = "four_accounts";
const CONCURRENT: usize = 24;
const SEQUENTIAL: usize = 41;
// Check 2 (PREREG_1B.md): the packer skips a conflicting case instead of closing the
// group there, and arm A2 (walks confined to two accounts) runs beside A.

fn read_cases(dir: &Path) -> Vec<GuardCase> {
    let mut out = Vec::new();
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    for p in paths {
        if p.file_name().unwrap() == "goals.json" || p.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let c: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        let mut inputs: Vec<(Action, String)> = c["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    Action::from_step(i["action"].as_str().unwrap(), &i["args"]).unwrap(),
                    i["expect"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let (last, expect) = inputs.pop().unwrap();
        out.push(GuardCase {
            id: c["goal"].as_str().unwrap().to_string(),
            prefix: inputs.into_iter().map(|i| i.0).collect(),
            last,
            expect,
        });
    }
    out
}

fn perms(n: usize) -> Vec<Vec<usize>> {
    if n == 0 {
        return vec![vec![]];
    }
    let mut out = Vec::new();
    for p in perms(n - 1) {
        for i in 0..=p.len() {
            let mut q = p.clone();
            q.insert(i, n - 1);
            out.push(q);
        }
    }
    out
}

/// Every case with a prefix and no `audit`, and its copies under every renaming of the
/// accounts (the model is symmetric in them), without duplicates.
fn copies(cases: &[GuardCase]) -> Vec<GuardCase> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for c in cases {
        if c.prefix.is_empty() || c.keys().len() == 4 {
            continue;
        }
        for p in perms(4) {
            let copy = GuardCase {
                id: String::new(),
                prefix: c.prefix.iter().map(|a| rename(a, &p)).collect(),
                last: rename(&c.last, &p),
                expect: c.expect.clone(),
            };
            let key = format!("{:?}{:?}", copy.prefix, copy.last);
            if seen.insert(key) {
                out.push(GuardCase {
                    id: format!("{}-{}", c.id, out.len()),
                    ..copy
                });
            }
        }
    }
    out
}

fn write_copies(dir: &Path, cases: &[GuardCase]) {
    std::fs::create_dir_all(dir).unwrap();
    for c in cases {
        let mut inputs: Vec<Value> = c
            .prefix
            .iter()
            .map(|a| json!({"action": a.name(), "args": a.args(), "expect": "taken"}))
            .collect();
        inputs.push(json!({"action": c.last.name(), "args": c.last.args(), "expect": c.expect}));
        let v = json!({"version": 1, "goal": c.id, "model": MODEL, "spec": "specs/bank/bank_cap8.spock",
            "family": "guard", "action": c.last.name(), "describes": "per-key copy", "drivable": true,
            "source": "generated", "inputs": inputs});
        std::fs::write(
            dir.join(format!("{}.json", c.id)),
            serde_json::to_string_pretty(&v).unwrap(),
        )
        .unwrap();
    }
    let goals: Vec<Value> = cases
        .iter()
        .map(|c| json!({"action": c.last.name(), "case": format!("{}.json", c.id), "describes": "per-key copy",
            "family": "guard", "id": c.id, "status": "reached"}))
        .collect();
    let manifest = json!({"complete": true, "goals": goals, "model": MODEL, "spec": "specs/bank/bank_cap8.spock", "version": 1});
    std::fs::write(
        dir.join("goals.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
}

fn row(arm: &str, runs: &[Mixed]) -> Value {
    json!({
        "arm": arm,
        "trace_caught": runs.iter().any(|m| m.trace_caught),
        "how": runs.iter().find(|m| m.trace_caught).map(|m| m.how.clone()).unwrap_or_default(),
        "missed": runs.iter().map(|m| m.missed.len()).sum::<usize>(),
        "assertion": runs.iter().find_map(|m| m.assertion.clone()),
        "cap_refusals": runs.iter().map(|m| m.cap_refusals).sum::<usize>(),
        "concurrent": runs.iter().map(|m| m.concurrent).sum::<usize>(),
        "sequential": runs.iter().map(|m| m.sequential).sum::<usize>(),
        "runs": runs.len(),
    })
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (cases_dir, out, seeds, rerun) = (
        PathBuf::from(&a[1]),
        PathBuf::from(&a[2]),
        a[3].parse::<u64>().unwrap(),
        a[4].clone(),
    );
    let bugs: Vec<Bug> = if a.len() > 5 {
        a[5..]
            .iter()
            .map(|n| *Bug::ALL.iter().find(|b| b.name() == n).expect("a bug name"))
            .collect()
    } else {
        Bug::ALL.to_vec()
    };
    let first: u64 = std::env::var("FIRST_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let spock = PathBuf::from(std::env::var("SPOCK_BIN").unwrap_or("spock".into()));
    let spec =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/bank/bank_cap8.spock");
    let delays = Delays {
        hold_us: 300,
        post_us: 300,
        window_us: 300,
    };
    let all = copies(&read_cases(&cases_dir));
    let copies_dir = out.join("copies");
    write_copies(&copies_dir, &all);
    let check = std::process::Command::new(&spock)
        .args([
            "cases",
            "check",
            &copies_dir.display().to_string(),
            "--spec",
            &spec.display().to_string(),
        ])
        .output()
        .unwrap();
    if !check.status.success() {
        panic!(
            "per-key copies don't check: {}{}",
            String::from_utf8_lossy(&check.stdout),
            String::from_utf8_lossy(&check.stderr)
        );
    }
    eprintln!("{} guard cases with copies", all.len());
    let mut rows = Vec::new();
    for &bug in &bugs {
        for k in [2usize, 4] {
            for seed in first..=seeds {
                let base = out.join(format!("runs/{}-k{k}-s{seed}-r{rerun}", bug.name()));
                let go = |name: &str, lanes: &[Vec<Action>], lasts: &[GuardCase], probes: usize| {
                    run_mixed(
                        &spock,
                        &spec,
                        MODEL,
                        &base.join(name),
                        bug,
                        seed,
                        lanes,
                        lasts,
                        probes,
                        delays,
                    )
                    .unwrap_or_else(|e| panic!("{}: {e}", base.display()))
                };
                // A.
                let ra = go("a", &walks(seed, k, CONCURRENT), &[], SEQUENTIAL);
                // A2: the same walks, confined to a seeded pair of accounts.
                let pair = {
                    let mut ids = vec![0usize, 1, 2, 3];
                    Rng::new(seed * 31 + 5).shuffle(&mut ids);
                    [ids[0], ids[1]]
                };
                let inpair: Vec<Action> = Action::all()
                    .into_iter()
                    .filter(|x| {
                        !matches!(x, Action::Audit) && keys(x).iter().all(|y| pair.contains(y))
                    })
                    .collect();
                let lanes2: Vec<Vec<Action>> = (0..k)
                    .map(|l| {
                        let mut rng = Rng::new(seed * 1000 + l as u64 + 1);
                        (0..CONCURRENT / k)
                            .map(|_| inpair[rng.below(inpair.len() as u64) as usize].clone())
                            .collect()
                    })
                    .collect();
                let ra2 = go("a2", &lanes2, &[], SEQUENTIAL);
                // B.
                let mut order = all.clone();
                Rng::new(seed * 104_729 + 7).shuffle(&mut order);
                // Groups first, up to the lane budget, so last inputs and probes can share the
                // sequential budget: every group's last inputs, then the probes after the last.
                let mut queue: std::collections::VecDeque<GuardCase> = order
                    .iter()
                    .cloned()
                    .cycle()
                    .take(order.len() * 4)
                    .collect();
                let (mut groups, mut used, mut lasts): (Vec<Vec<GuardCase>>, usize, usize) =
                    (Vec::new(), 0, 0);
                loop {
                    let mut group: Vec<GuardCase> = Vec::new();
                    let mut taken: Vec<usize> = Vec::new();
                    let mut size = 0;
                    let mut rest = std::collections::VecDeque::new();
                    while let Some(c) = queue.pop_front() {
                        let ks = c.keys();
                        let fits = used + size + c.prefix.len() <= CONCURRENT
                            && lasts + group.len() < SEQUENTIAL;
                        if fits && !ks.iter().any(|x| taken.contains(x)) {
                            taken.extend(ks);
                            size += c.prefix.len();
                            group.push(c);
                        } else {
                            rest.push_back(c);
                        }
                    }
                    queue = rest;
                    if group.is_empty() {
                        break;
                    }
                    used += size;
                    lasts += group.len();
                    groups.push(group);
                }
                let mut rb = Vec::new();
                let n = groups.len();
                for (g, group) in groups.iter().enumerate() {
                    let mut lanes = vec![Vec::new(); k];
                    for (i, c) in group.iter().enumerate() {
                        lanes[i % k].extend(c.prefix.iter().cloned());
                    }
                    let probes = if g + 1 == n { SEQUENTIAL - lasts } else { 0 };
                    rb.push(go(&format!("b{g}"), &lanes, group, probes));
                }
                // C.
                let case = &order[0];
                let ks = case.keys();
                let others: Vec<Action> = Action::all()
                    .into_iter()
                    .filter(|x| {
                        !matches!(x, Action::Audit) && keys(x).iter().all(|y| !ks.contains(y))
                    })
                    .collect();
                let mut lanes = vec![case.prefix.clone()];
                let rest = CONCURRENT - case.prefix.len();
                for l in 1..k {
                    let mut rng = Rng::new(seed * 1000 + l as u64 + 1);
                    lanes.push(
                        (0..rest / (k - 1))
                            .map(|_| others[rng.below(others.len() as u64) as usize].clone())
                            .collect(),
                    );
                }
                let rc = go("c", &lanes, std::slice::from_ref(case), SEQUENTIAL - 1);
                let r = json!({"bug": bug.name(), "k": k, "seed": seed, "rerun": rerun,
                    "a": row("a", &[ra]), "a2": row("a2", &[ra2]), "b": row("b", &rb), "c": row("c", &[rc])});
                rows.push(r);
            }
            eprintln!("{} k={k} done", bug.name());
        }
    }
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("rows.json"),
        serde_json::to_string_pretty(&rows).unwrap(),
    )
    .unwrap();
}
