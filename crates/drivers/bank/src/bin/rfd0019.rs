//! F0004's edge-soundness experiment over the bank store.
//!
//!     cargo run --release -p bank-driver --bin rfd0019 -- CASES_DIR OUT_DIR [SEEDS]
//!
//! Needs `spock` on the PATH or `$SPOCK_BIN`, built with F0004's prototype (stutter-only
//! lines, `--strict` under `--log`). Writes every run's logs and `run.json` under
//! OUT_DIR/runs, and the table to OUT_DIR/results.{json,md}.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bank_driver::store::Bug;
use bank_driver::{
    Case, Delays, DriverBug, Rng, Setup, held, random_cases, read_cases, replay, run,
};
use serde_json::{Value, json};

const MODEL: &str = "two_accounts";
const RANDOM_TOTAL: usize = 12;

/// A workload, its `k`, and its runs, each a list of lanes, each a list of cases.
type Plan = (String, String, Vec<Vec<Vec<Case>>>);

#[derive(Default)]
struct Cell {
    runs: usize,
    failed: usize,
    /// Runs where the seeded bug manifested, and those of them that failed.
    manifested: usize,
    caught: usize,
    /// Runs in which some hold gave up instead of seeing its condition.
    unmet: usize,
    edges: usize,
    wrong: usize,
    outcomes: BTreeMap<String, usize>,
    seconds: f64,
    most: u64,
}

fn deal(cases: &[Case], k: usize, rng: &mut Rng) -> Vec<Vec<Case>> {
    let mut cases = cases.to_vec();
    rng.shuffle(&mut cases);
    let mut lanes = vec![Vec::new(); k];
    for (i, c) in cases.into_iter().enumerate() {
        lanes[i % k].push(c);
    }
    lanes
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cases_dir = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    let seeds: u64 = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(20);
    let spock = std::env::var_os("SPOCK_BIN")
        .map(PathBuf::from)
        .unwrap_or("spock".into());
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../specs/bank/bank.spock");
    let spec = spec.canonicalize().unwrap();
    let cases = read_cases(&cases_dir).unwrap();
    let delays = Delays {
        hold_us: 300,
        post_us: 300,
        window_us: 300,
    };

    let mut setups: Vec<(Bug, DriverBug)> =
        Bug::ALL.iter().map(|b| (*b, DriverBug::None)).collect();
    setups.push((Bug::None, DriverBug::LateClock));
    setups.push((Bug::None, DriverBug::EarlyCount));
    setups.push((Bug::None, DriverBug::AckBeforeApply));
    setups.push((Bug::None, DriverBug::ApplierWaits));

    // (workload, k, bug, driver bug) -> cell
    let mut table: BTreeMap<(String, String, &str, &str), Cell> = BTreeMap::new();
    // (case, k) -> (as expected, runs), correct store and driver.
    let mut per_case: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    for seed in 1..=seeds {
        for &(bug, driver) in &setups {
            let setup = Setup {
                bug,
                driver,
                seed,
                delays,
                barrier_probes: false,
            };
            let mut plans: Vec<Plan> = Vec::new();
            let mut rng = Rng::new(seed);
            // k = 1 as RFD0016 replays it: each case alone on a fresh store.
            plans.push((
                "cases".into(),
                "1 fresh".into(),
                cases.iter().map(|c| vec![vec![c.clone()]]).collect(),
            ));
            plans.push((
                "cases".into(),
                "1 shared".into(),
                vec![deal(&cases, 1, &mut rng)],
            ));
            for k in [2, 4] {
                plans.push((
                    "cases".into(),
                    k.to_string(),
                    vec![deal(&cases, k, &mut rng)],
                ));
            }
            for k in [1, 2, 4] {
                let lanes: Vec<Vec<Case>> = random_cases(k, RANDOM_TOTAL / k, &mut rng)
                    .into_iter()
                    .map(|c| vec![c])
                    .collect();
                // The same walks, ending with every input probed after the barrier.
                plans.push(("walks_probed".into(), k.to_string(), vec![lanes.clone()]));
                plans.push(("random".into(), k.to_string(), vec![lanes]));
            }
            if bug == Bug::None {
                for kind in ["held_return", "held_apply"] {
                    plans.push((kind.into(), "2".into(), vec![held(kind)]));
                }
            }
            // RFD0016's replay proper: each case alone, one trace, observed after every step.
            {
                let cell = table
                    .entry(("cases".into(), "1 replay".into(), bug.name(), driver.name()))
                    .or_default();
                for case in &cases {
                    let dir = out.join("runs").join(format!(
                        "replay-{}-{}-{}-s{seed}",
                        case.id,
                        bug.name(),
                        driver.name()
                    ));
                    let exit = replay(&spock, &spec, MODEL, &dir, case, &setup)
                        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
                    cell.runs += 1;
                    cell.failed += usize::from(exit == 14);
                }
            }
            for (workload, k, runs) in plans {
                let cell = table
                    .entry((workload.clone(), k.clone(), bug.name(), driver.name()))
                    .or_default();
                for (i, lanes) in runs.iter().enumerate() {
                    let dir = out.join("runs").join(format!(
                        "{workload}-k{}-{}-{}-s{seed}-{i}",
                        k.replace(' ', "_"),
                        bug.name(),
                        driver.name()
                    ));
                    let setup = Setup {
                        barrier_probes: workload == "walks_probed",
                        ..setup.clone()
                    };
                    let r = run(&spock, &spec, MODEL, &dir, lanes, &setup)
                        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
                    cell.runs += 1;
                    cell.failed += usize::from(r.exit == 14);
                    cell.manifested += usize::from(r.manifested);
                    cell.unmet += usize::from(r.holds_unmet > 0);
                    cell.caught += usize::from(r.manifested && r.exit == 14);
                    cell.edges += r.edges;
                    cell.wrong += r.wrong_edges;
                    cell.seconds += r.seconds;
                    cell.most = cell.most.max(r.most);
                    for (case, o) in &r.outcomes {
                        *cell.outcomes.entry(o.clone()).or_default() += 1;
                        if workload == "cases" && bug == Bug::None && driver == DriverBug::None {
                            let e = per_case.entry((case.clone(), k.clone())).or_insert((0, 0));
                            e.0 += usize::from(o == "as_expected");
                            e.1 += 1;
                        }
                    }
                }
            }
        }
        eprintln!("seed {seed} done");
    }

    let mut rows = Vec::new();
    let mut md = String::from(
        "| workload | k | store bug | driver bug | runs | failed | held errors | bug showed | caught when shown | edges | wrong edges | as_expected | missed | inconclusive | unjudged | mean s | most |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for ((w, k, bug, driver), c) in &table {
        let o = |name: &str| c.outcomes.get(name).copied().unwrap_or(0);
        let total: usize = c.outcomes.values().sum();
        md.push_str(&format!(
            "| {w} | {k} | {bug} | {driver} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:.3} | {} |\n",
            c.runs, c.failed, c.unmet, c.manifested, c.caught, c.edges, c.wrong,
            if total > 0 { format!("{} ({:.0}%)", o("as_expected"), 100.0 * o("as_expected") as f64 / total as f64) } else { "-".into() },
            o("missed"), o("inconclusive"), o("unjudged"),
            c.seconds / c.runs as f64, c.most
        ));
        rows.push(json!({"workload": w, "k": k, "bug": bug, "driver_bug": driver, "runs": c.runs,
            "failed": c.failed, "holds_unmet_runs": c.unmet, "manifested": c.manifested, "caught": c.caught, "edges": c.edges, "wrong_edges": c.wrong, "outcomes": c.outcomes,
            "mean_seconds": c.seconds / c.runs as f64, "most": c.most}));
    }
    let ks = ["1 fresh", "1 shared", "2", "4"];
    md.push_str("\n| case | last input | ");
    md.push_str(&ks.join(" | "));
    md.push_str(" |\n|---|---|---|---|---|---|\n");
    for case in &cases {
        let last = case.inputs.last().unwrap();
        md.push_str(&format!(
            "| {} | `{}{}` {} |",
            case.id,
            last.action.name().trim_start_matches("State::"),
            last.action
                .args()
                .to_string()
                .replace('[', "(")
                .replace(']', ")"),
            last.expect
        ));
        for k in ks {
            let (hit, n) = per_case
                .get(&(case.id.clone(), k.to_string()))
                .copied()
                .unwrap_or((0, 0));
            md.push_str(&format!(" {hit}/{n} |"));
        }
        md.push('\n');
    }
    let per_case_json: Vec<Value> = per_case
        .iter()
        .map(|((c, k), (hit, n))| json!({"case": c, "k": k, "as_expected": hit, "runs": n}))
        .collect();
    let results: Value = json!({"per_case": per_case_json,"version": 1, "seeds": seeds, "delays_us": {"hold": delays.hold_us, "post": delays.post_us, "window": delays.window_us},
        "cases": cases.iter().map(|c| &c.id).collect::<Vec<_>>(), "rows": rows});
    std::fs::write(
        out.join("results.json"),
        serde_json::to_string_pretty(&results).unwrap(),
    )
    .unwrap();
    std::fs::write(out.join("results.md"), &md).unwrap();
    print!("{md}");
}
