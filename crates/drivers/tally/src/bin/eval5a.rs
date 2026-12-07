//! Step 5a of the flaky-target design (DESIGN.md rev 6, section 8): originals shrunk under
//! A0, A0k5 and R5_1 at 1 worker, each final classed from reruns.
//!
//!     cargo run --release -p tally-driver --bin eval5a -- OUT N [SHARD OF] [MODE] [ARMS] [BASE]
//!
//! `N` originals for this shard: walks (15 inputs per lane, `k = 2`, walk seeds `BASE + SHARD`,
//! `BASE + SHARD + OF`, ...; BASE defaults to 0, and an extension uses another) whose one run fails with the target signature (`incr`). MODE is `race`
//! (default: step 5a's untuned target, every bug on, `eps = 0.03`) or `dice` (cell C9 of the
//! simulator, `q = 0.5, 0.5`, `q_t = 0.5`, `eps = 0.03`: checks the shrinker against
//! `sim/lanes_eval.py`). ARMS defaults to `A0,A0k5,R5_1`.
//!
//! A final is classed from up to 100 reruns, extended to 400 if undecided: `race` (a target
//! failure with a fired `lost_incr` record), `drifted` (at least 5 target failures, none
//! fired), else `undetermined`. Writes one JSON line per original to
//! `OUT/eval5a-SHARD.jsonl`; `scripts/eval5a.py` tests clauses (a), (a') and (b).

use std::io::Write;
use std::path::PathBuf;

use harness::lane_shrink::{Rule, length, shrink};
use harness::lanes::Program;
use serde_json::json;
use tally_driver::dice::Dice;
use tally_driver::{Setup, eval_walk, fired, race, target, target_failure};

const EPS: f64 = 0.03;

/// (race seen, target failures, runs) from up to `n` reruns, stopping at the first race.
fn reruns(setup: &Setup, p: &Program, n: usize, dir: &std::path::Path) -> (bool, usize, usize) {
    let t = target();
    let (mut hits, mut runs) = (0, 0);
    while runs < n {
        let run = setup.run(p, &t, dir).unwrap();
        runs += 1;
        if target_failure(&run) {
            hits += 1;
            if fired(&run, "lost_incr") {
                return (true, hits, runs);
            }
        }
    }
    (false, hits, runs)
}

fn class(setup: &Setup, p: &Program, dir: &std::path::Path) -> serde_json::Value {
    let (mut race, mut hits, mut runs) = reruns(setup, p, 100, dir);
    if !race && hits < 5 {
        let (r, h, n) = reruns(setup, p, 300, dir);
        race = r;
        hits += h;
        runs += n;
    }
    let class = if race {
        "race"
    } else if hits >= 5 {
        "drifted"
    } else {
        "undetermined"
    };
    json!({"class": class, "target_failures": hits, "reruns": runs})
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(&args[1]);
    let n: usize = args[2].parse().unwrap();
    let shard: u64 = args.get(3).map_or(1, |s| s.parse().unwrap());
    let of: u64 = args.get(4).map_or(1, |s| s.parse().unwrap());
    let mode = args.get(5).map_or("race", String::as_str);
    let arms: Vec<Rule> = args
        .get(6)
        .map_or("A0,A0k5,R5_1", String::as_str)
        .split(',')
        .map(|a| Rule::parse(a).unwrap_or_else(|| panic!("no arm {a}")))
        .collect();
    let base: u64 = args.get(7).map_or(0, |s| s.parse().unwrap());
    let setup = match mode {
        "race" => race(EPS),
        "dice" => Setup::Dice {
            dice: Dice {
                q: [0.5, 0.5],
                q_t: 0.5,
                eps: EPS,
            },
        },
        other => panic!("no mode {other}"),
    };
    std::fs::create_dir_all(&out).unwrap();
    let t = target();
    let dir = out.join(format!("scratch-{shard}"));
    let mut file = std::fs::File::create(out.join(format!("eval5a-{base}-{shard}.jsonl"))).unwrap();
    let (mut found, mut w) = (0, base + shard);
    let mut scanned = 0;
    while found < n {
        let p = eval_walk(w);
        let walk_seed = w;
        w += of;
        scanned += 1;
        let first = setup.run(&p, &t, &dir).unwrap();
        if !target_failure(&first) {
            continue;
        }
        found += 1;
        let mut rec = json!({
            "walk": walk_seed,
            "mode": mode,
            "len_walk": length(&p),
            "race0": fired(&first, "lost_incr"),
            "fired0": first.record["fired"],
            "scanned": scanned,
        });
        for &rule in &arms {
            let mut run = |c: &Program| setup.run(c, &t, &dir);
            let s = shrink(&p, &first, setup.mode(), rule, &mut run).unwrap();
            rec["len0"] = json!(length(&s.start));
            let c = class(&setup, &s.fin, &dir);
            rec[rule.name()] = json!({
                "len": length(&s.fin),
                "runs": s.runs,
                "final": s.fin,
                "tried": s.tried,
                "accepted": s.accepted,
                "calibration": s.calibration,
                "class": c,
            });
        }
        eprintln!(
            "shard {shard} original {found} (walk {walk_seed}): {}",
            arms.iter()
                .map(|r| format!(
                    "{} {} {}",
                    r.name(),
                    rec[r.name()]["len"],
                    rec[r.name()]["class"]["class"]
                ))
                .collect::<Vec<_>>()
                .join(", ")
        );
        writeln!(file, "{rec}").unwrap();
        file.flush().unwrap();
    }
}
