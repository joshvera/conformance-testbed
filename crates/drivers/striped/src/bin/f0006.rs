//! F0006 stage 1. Usage: `f0006 OUT SEEDS [RERUN]`, with `SPOCK_BIN` the prototype spock.
//! For every store bug, `k` in {2, 4} and seed in 1..=SEEDS: F0004's walks and probes, and
//! the stress baseline with the same driver-call budget. Writes OUT/results.json and
//! OUT/results.md.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::json;
use striped_driver::store::Bug;
use striped_driver::{Delays, run_stress, run_walks, walks};

/// Walk inputs per run, over all lanes (pre-registered in PREREG.md).
const WALK: usize = 24;
/// The baseline's driver calls per run: the walk plus one call per probe (41 inputs).
const STRESS: usize = 64;
const MODEL: &str = "four_accounts";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(&args[1]);
    let seeds: u64 = args[2].parse().unwrap();
    let rerun = args.get(3).cloned().unwrap_or_else(|| "0".into());
    let spock = PathBuf::from(std::env::var("SPOCK_BIN").unwrap_or("spock".into()));
    let spec = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/bank/bank.spock");
    let delays = Delays {
        hold_us: 300,
        post_us: 300,
        window_us: 300,
    };
    let mut rows = Vec::new();
    let mut table: BTreeMap<
        (String, usize),
        (u64, u64, BTreeMap<String, u64>, BTreeMap<String, u64>),
    > = BTreeMap::new();
    for &bug in Bug::ALL {
        for k in [2usize, 4] {
            let cell = table.entry((bug.name().into(), k)).or_default();
            for seed in 1..=seeds {
                let dir = out.join(format!("runs/{}-k{k}-s{seed}-r{rerun}", bug.name()));
                let w = run_walks(
                    &spock,
                    &spec,
                    MODEL,
                    &dir,
                    bug,
                    seed,
                    &walks(seed, k, WALK),
                    delays,
                )
                .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
                let s = run_stress(bug, seed, &walks(seed, k, STRESS), delays);
                if w.caught {
                    cell.0 += 1;
                    *cell.2.entry(w.how.clone()).or_default() += 1;
                }
                if s.caught {
                    cell.1 += 1;
                    let kind = ["outside", "nothing in flight", "< 0", "total", "deposited"]
                        .into_iter()
                        .find(|w| s.how.contains(w))
                        .unwrap_or("other")
                        .to_string();
                    *cell.3.entry(kind).or_default() += 1;
                }
                rows.push(
                    json!({"bug": bug.name(), "k": k, "seed": seed, "rerun": rerun,
                    "walks": {"caught": w.caught, "how": w.how, "calls": w.calls},
                    "stress": {"caught": s.caught, "how": s.how, "calls": s.calls}}),
                );
            }
            eprintln!("{} k={k}: walks {} stress {}", bug.name(), cell.0, cell.1);
        }
    }
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("results.json"),
        serde_json::to_string_pretty(&rows).unwrap(),
    )
    .unwrap();
    let mut md = format!(
        "Rerun {rerun}, {seeds} seeds, walk {WALK} inputs + probes vs stress {STRESS} calls.\n\n| bug | k | walks + probes caught | how | stress caught | how |\n|---|---|---|---|---|---|\n"
    );
    for ((bug, k), (w, s, wh, sh)) in &table {
        md += &format!("| {bug} | {k} | {w}/{seeds} | {wh:?} | {s}/{seeds} | {sh:?} |\n");
    }
    std::fs::write(out.join("results.md"), md).unwrap();
}
