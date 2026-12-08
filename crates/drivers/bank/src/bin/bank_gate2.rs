//! Gate 2 of the flaky-target design on `bank` (`harness::lane_gate`): `k = 2` walks
//! (`random_cases(2, 6)` from a walk seed), `lost_update` in the store, barrier probes off,
//! through `harness::lanes` and [`bank_driver::LaneRig`]. A rerun keeps the walk and varies
//! the delay seed; a hit is any failure (a correct store fails 0 of 1,600 lane runs).
//!
//!     cargo run --release -p bank-driver --bin bank_gate2 -- OUT_DIR [WALKS] [RERUNS] [SCREEN]
//!     python3 -I crates/harness/scripts/lane_gate2.py OUT_DIR/gate2.json
//!
//! `results/gate2/` is the first run, through `rfd0019`'s runner (commit 8ef2972);
//! `results/gate2-lanes/` the same gate through `harness::lanes`.

use std::path::PathBuf;

use bank_driver::store::Bug;
use bank_driver::{Delays, LaneRig, Rng, program, random_cases};
use harness::lane_gate::{Gate2, gate2};
use harness::lanes::{self, Mode, Target};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num = |i: usize, d: u64| args.get(i).map_or(d, |s| s.parse().unwrap());
    let target = Target {
        spock: harness::spock(),
        spec: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../specs/bank/bank.spock")
            .canonicalize()
            .unwrap(),
        model: "two_accounts".into(),
    };
    let delays = Delays {
        hold_us: 300,
        post_us: 300,
        window_us: 300,
    };
    let walk = |w: u64| program(&random_cases(2, 6, &mut Rng::new(w)));
    let run = |p: &lanes::Program, seed: u64, dir: &std::path::Path| {
        let rig = LaneRig::new(Bug::LostUpdate, p.len(), seed, delays);
        lanes::run(&rig, p, Mode::Free, &target, dir)
    };
    let hit = |r: &lanes::LaneRun| r.failure.is_some();
    gate2(&Gate2 {
        out: PathBuf::from(&args[1]),
        walks: num(2, 150),
        reruns: num(3, 400),
        screen: num(4, 20),
        walk: &walk,
        run: &run,
        hit: &hit,
    });
}
