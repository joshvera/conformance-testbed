//! Gates 3 and 4 of the flaky-target design (section 7).
//!
//!     cargo run --release -p tally-driver --bin gates -- gate3 OUT [WALKS]
//!     cargo run --release -p tally-driver --bin gates -- gate4 OUT EPS [PROGRAMS] [RUNS]
//!
//! Gate 3: the correct store, `race` and `dice`, `WALKS` walks each (default 1,000, 15
//! inputs per lane): every run must pass. Gate 4: `PROGRAMS` walks (default 50), each run
//! `RUNS` times (default 400) in `dice` at `q = 0.5, 0.5`, `q_t = 0.5` and `EPS`; writes the
//! count of each signature and the side-channel cross-check per program to
//! `OUT/gate4-EPS.json`, which `scripts/gate4.py` tests against the simulator's exact rates.

use std::collections::BTreeMap;
use std::path::PathBuf;

use harness::Rng;
use serde_json::json;
use tally_driver::dice::Dice;
use tally_driver::race::Delays;
use tally_driver::{Bugs, Setup, action, parallel, target, walk};

const PER_LANE: usize = 15;
const WORKERS: usize = 4;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).unwrap();
    let t = target();
    match args[1].as_str() {
        "gate3" => {
            let walks: usize = args.get(3).map_or(1000, |s| s.parse().unwrap());
            let mut result = BTreeMap::new();
            for setup in [
                Setup::Race {
                    bugs: Bugs::NONE,
                    delays: Delays::BANK,
                },
                Setup::Dice {
                    dice: Dice {
                        q: [0.0, 0.0],
                        q_t: 0.0,
                        eps: 0.0,
                    },
                },
            ] {
                let name = if matches!(setup, Setup::Race { .. }) {
                    "race"
                } else {
                    "dice"
                };
                let actions = parallel(walks, WORKERS, &out.join("scratch"), |i, dir| {
                    let p = walk(&mut Rng::new(i as u64 + 1), 2, PER_LANE);
                    let run = setup.run(&p, &t, dir).unwrap();
                    if run.failure.is_some() {
                        let keep = out.join(format!("gate3-{name}-fail-{i}"));
                        let _ = std::fs::remove_dir_all(&keep);
                        std::fs::rename(dir, &keep).unwrap();
                    }
                    action(&run)
                });
                let failed = actions.iter().filter(|a| *a != "pass").count();
                eprintln!("gate 3 {name}: {failed} of {walks} failed");
                result.insert(name, json!({"walks": walks, "failed": failed}));
            }
            std::fs::write(
                out.join("gate3.json"),
                serde_json::to_string_pretty(&result).unwrap(),
            )
            .unwrap();
        }
        "gate4" => {
            let eps: f64 = args[3].parse().unwrap();
            let programs: usize = args.get(4).map_or(50, |s| s.parse().unwrap());
            let runs: usize = args.get(5).map_or(400, |s| s.parse().unwrap());
            let setup = Setup::Dice {
                dice: Dice {
                    q: [0.5, 0.5],
                    q_t: 0.5,
                    eps,
                },
            };
            let walks: Vec<_> = (0..programs)
                .map(|i| walk(&mut Rng::new(10_000 + i as u64), 2, PER_LANE))
                .collect();
            let n = programs * runs;
            let results = parallel(n, WORKERS, &out.join("scratch"), |j, dir| {
                let p = &walks[j / runs];
                let run = setup.run(p, &t, dir).unwrap();
                let fired = run.record["fired"].as_array().map_or(0, |f| f.len());
                (action(&run), fired > 0)
            });
            let mut per = Vec::new();
            for (i, w) in walks.iter().enumerate() {
                let mut counts: BTreeMap<String, usize> = BTreeMap::new();
                let (mut fired_passed, mut failed_unfired) = (0, 0);
                for (a, fired) in &results[i * runs..(i + 1) * runs] {
                    *counts.entry(a.clone()).or_default() += 1;
                    if *fired && a == "pass" {
                        fired_passed += 1;
                    }
                    if !*fired && a != "pass" {
                        failed_unfired += 1;
                    }
                }
                per.push(json!({
                    "program": w.iter().map(|l| l.iter().map(|x| tally_driver::op::Op::of(x).unwrap().sim()).collect::<Vec<_>>()).collect::<Vec<_>>(),
                    "counts": counts,
                    "fired_but_passed": fired_passed,
                    "failed_without_firing": failed_unfired,
                }));
            }
            std::fs::write(
                out.join(format!("gate4-{eps}.json")),
                serde_json::to_string_pretty(&json!({"eps": eps, "q": [0.5, 0.5], "q_t": 0.5, "runs": runs, "programs": per})).unwrap(),
            )
            .unwrap();
            eprintln!("gate 4 eps {eps}: {n} runs written");
        }
        other => panic!("unknown gate {other}"),
    }
}
