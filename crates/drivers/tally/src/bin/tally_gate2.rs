//! Gate 2 of the flaky-target design on untuned `tally` `race` (step 5a's setup: every bug
//! on, `eps = 0.03`), through `harness::lane_gate`; a hit is a failure with the target
//! signature (`incr`). Then the 5b go/no-go: 50 walks that fail with it, rerun 20 times
//! each; 5b may run only if at least 5 fail 16 or more of 20.
//!
//!     cargo run --release -p tally-driver --bin tally_gate2 -- OUT_DIR [WALKS] [RERUNS] [SCREEN]
//!     python3 -I crates/harness/scripts/lane_gate2.py OUT_DIR/gate2.json

use std::path::{Path, PathBuf};

use harness::lane_gate::{Gate2, gate2};
use harness::lanes::{LaneRun, Program};
use serde_json::json;
use tally_driver::{eval_walk, race, target, target_failure};

const EPS: f64 = 0.03;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num = |i: usize, d: u64| args.get(i).map_or(d, |s| s.parse().unwrap());
    let out = PathBuf::from(&args[1]);
    let t = target();
    let setup = race(EPS);
    let run = |p: &Program, _seed: u64, dir: &Path| setup.run(p, &t, dir);
    let hit = |r: &LaneRun| target_failure(r);
    gate2(&Gate2 {
        out: out.clone(),
        walks: num(2, 400),
        reruns: num(3, 400),
        screen: num(4, 20),
        walk: &eval_walk,
        run: &run,
        hit: &hit,
    });

    // The 5b go/no-go, on walks whose first run fails with the target signature.
    let dir = out.join("scratch");
    let mut walks = Vec::new();
    let mut w = 100_000u64;
    while walks.len() < 50 {
        w += 1;
        let p = eval_walk(w);
        if !target_failure(&setup.run(&p, &t, &dir).unwrap()) {
            continue;
        }
        let hits = (0..20)
            .filter(|_| target_failure(&setup.run(&p, &t, &dir).unwrap()))
            .count();
        eprintln!("go/no-go walk {w}: {hits}/20");
        walks.push(json!({"walk": w, "hits": hits}));
    }
    let high = walks
        .iter()
        .filter(|x| x["hits"].as_u64().unwrap() >= 16)
        .count();
    std::fs::write(
        out.join("go-no-go.json"),
        serde_json::to_string_pretty(
            &json!({"walks": walks, "at_least_16_of_20": high, "go": high >= 5}),
        )
        .unwrap(),
    )
    .unwrap();
    eprintln!("5b go/no-go: {high} of 50 fail 16 or more of 20");
}
