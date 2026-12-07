//! Gate 2 of the flaky-target design (`spock-testgen/flaky-target/DESIGN.md` rev 6, section
//! 7): do reruns of one failing lane program behave like independent draws, does load change
//! their rate, and does deleting an input that precedes the failing line leave the rate
//! comparable?
//!
//!     cargo run --release -p bank-driver --bin gate2 -- OUT_DIR [WALKS] [RERUNS] [SCREEN]
//!
//! A program is a `k = 2` walk (`random_cases(2, 6)` from a walk seed), `lost_update` in the
//! store, barrier probes off. A rerun keeps the program and varies `Setup::seed`, which seeds
//! only the lanes' delays, so every draw of timing is fresh; `rfd0019` ties walk and delays
//! to one seed, which is why this runner exists.
//!
//! 1. Screen walk seeds `1..=WALKS` with `SCREEN` runs each (default 20); keep 10 programs
//!    with 4-16 hits (rate 0.2-0.8) and up to 5 with at least 19.
//! 2. Each kept program: `RERUNS` runs (default 400) at 1 worker, in order, and `RERUNS`
//!    runs at 4 workers at once.
//! 3. From the program's first failing run at 1 worker, find the failing line `x` and delete
//!    one taken input, picked by seed, that is not `x` and precedes it by the lane clocks
//!    (lane `b`, own count `j <= x.clock[b]`, or an earlier line of `x`'s lane); rerun the
//!    shorter program `RERUNS` times at 1 worker.
//!
//! Writes `OUT_DIR/screen.json` and `OUT_DIR/gate2.json` (every hit sequence);
//! `scripts/gate2.py` computes the statistics.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bank_driver::store::Bug;
use bank_driver::{Case, Delays, DriverBug, Rng, Setup, random_cases, run};
use serde_json::{Value, json};

const MODEL: &str = "two_accounts";
const PER_LANE: usize = 6;
const MID: usize = 10;
const HIGH: usize = 5;
const WORKERS: usize = 4;

/// Which batch of reruns a seed belongs to, so no two runs share a delay seed.
#[derive(Clone, Copy)]
enum Phase {
    Screen = 1,
    One = 2,
    Four = 3,
    Deleted = 4,
}

struct Ctx {
    spock: PathBuf,
    spec: PathBuf,
    out: PathBuf,
}

fn walk(seed: u64) -> Vec<Vec<Case>> {
    random_cases(2, PER_LANE, &mut Rng::new(seed))
        .into_iter()
        .map(|c| vec![c])
        .collect()
}

fn setup(program: u64, phase: Phase, i: u64) -> Setup {
    Setup {
        bug: Bug::LostUpdate,
        driver: DriverBug::None,
        seed: program * 1_000_000 + phase as u64 * 100_000 + i,
        delays: Delays {
            hold_us: 300,
            post_us: 300,
            window_us: 300,
        },
        barrier_probes: false,
    }
}

/// One run; whether `spock trace` reported a divergence.
fn once(ctx: &Ctx, dir: &Path, lanes: &[Vec<Case>], setup: &Setup) -> bool {
    let r = run(&ctx.spock, &ctx.spec, MODEL, dir, lanes, setup)
        .unwrap_or_else(|e| panic!("run failed: {e}"));
    r.exit == 14
}

/// `n` runs at 1 worker, in order; keeps the first failing run's files in `keep`.
fn sequential(
    ctx: &Ctx,
    lanes: &[Vec<Case>],
    program: u64,
    phase: Phase,
    n: u64,
    keep: Option<&Path>,
) -> Vec<bool> {
    let dir = ctx.out.join("scratch");
    let mut kept = false;
    (0..n)
        .map(|i| {
            let hit = once(ctx, &dir, lanes, &setup(program, phase, i));
            if let (true, false, Some(keep)) = (hit, kept, keep) {
                let _ = std::fs::remove_dir_all(keep);
                std::fs::rename(&dir, keep).unwrap();
                kept = true;
            }
            hit
        })
        .collect()
}

/// `n` runs on `WORKERS` threads at once; hits in seed order.
fn concurrent(ctx: &Ctx, lanes: &[Vec<Case>], program: u64, n: u64) -> Vec<bool> {
    let hits = Mutex::new(vec![false; n as usize]);
    let next = Mutex::new(0u64);
    std::thread::scope(|s| {
        for w in 0..WORKERS {
            let (hits, next) = (&hits, &next);
            s.spawn(move || {
                let dir = ctx.out.join(format!("scratch-w{w}"));
                loop {
                    let i = {
                        let mut n0 = next.lock().unwrap();
                        let i = *n0;
                        *n0 += 1;
                        i
                    };
                    if i >= n {
                        break;
                    }
                    let hit = once(ctx, &dir, lanes, &setup(program, Phase::Four, i));
                    hits.lock().unwrap()[i as usize] = hit;
                }
            });
        }
    });
    hits.into_inner().unwrap()
}

/// A lane line: its lane, line number, and clock (every lane's entry; missing ones are 0).
struct Line {
    lane: usize,
    line: u64,
    clock: [u64; 2],
}

fn lane_lines(dir: &Path, lane: usize) -> Vec<Line> {
    let text = std::fs::read_to_string(dir.join(format!("l{}.jsonl", lane + 1))).unwrap();
    text.lines()
        .enumerate()
        .filter_map(|(n, l)| {
            let v: Value = serde_json::from_str(l).unwrap();
            let c = v.get("clock")?;
            let at = |b: usize| c[format!("l{}", b + 1)].as_u64().unwrap_or(0);
            Some(Line {
                lane,
                line: n as u64 + 1,
                clock: [at(0), at(1)],
            })
        })
        .collect()
}

/// The deletion: from a failing run's files, the (lane, input index) to delete, and what
/// was seen. `None` if no taken input precedes the failing line.
fn pick_deletion(dir: &Path, program: u64) -> (Option<(usize, usize)>, Value) {
    let trace: Value =
        serde_json::from_slice(&std::fs::read(dir.join("trace.json")).unwrap()).unwrap();
    let record: Value =
        serde_json::from_slice(&std::fs::read(dir.join("run.json")).unwrap()).unwrap();
    let outcome = &trace["outcome"];
    let log = outcome["log"].as_str().unwrap_or("").to_string();
    let xline = outcome["line"].as_u64().unwrap_or(0);
    let lines: Vec<Line> = (0..2).flat_map(|l| lane_lines(dir, l)).collect();
    // On the barrier line (log `last`), every lane line precedes it.
    let x = lines
        .iter()
        .find(|l| format!("l{}", l.lane + 1) == log && l.line == xline);
    let precedes = |y: &Line| match x {
        None => log == "last",
        Some(x) if y.lane == x.lane => y.line < x.line,
        Some(x) => y.clock[y.lane] <= x.clock[y.lane],
    };
    let candidates: Vec<&Line> = lines
        .iter()
        .filter(|y| x.is_none_or(|x| !(y.lane == x.lane && y.line == x.line)))
        .filter(|y| precedes(y))
        .collect();
    let seen = json!({
        "outcome": outcome,
        "x": x.map(|x| json!({"lane": x.lane, "line": x.line, "clock": x.clock})),
        "candidates": candidates.iter().map(|y| json!({"lane": y.lane, "line": y.line})).collect::<Vec<_>>(),
    });
    if candidates.is_empty() {
        return (None, seen);
    }
    let y = candidates[Rng::new(program * 31 + 7).below(candidates.len() as u64) as usize];
    let index = record["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["lane"] == format!("l{}", y.lane + 1) && i["line"] == json!(y.line))
        .and_then(|i| i["index"].as_u64())
        .expect("every taken line has an input") as usize;
    let mut seen = seen;
    seen["deleted"] = json!({"lane": y.lane, "line": y.line, "index": index});
    (Some((y.lane, index)), seen)
}

fn bits(hits: &[bool]) -> String {
    hits.iter().map(|h| if *h { '1' } else { '0' }).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(&args[1]);
    let walks: u64 = args.get(2).map_or(150, |s| s.parse().unwrap());
    let reruns: u64 = args.get(3).map_or(400, |s| s.parse().unwrap());
    let screen_n: u64 = args.get(4).map_or(20, |s| s.parse().unwrap());
    let spock = std::env::var_os("SPOCK_BIN").map_or("spock".into(), PathBuf::from);
    let spec = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../specs/bank/bank.spock")
        .canonicalize()
        .unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let ctx = Ctx {
        spock,
        spec,
        out: out.clone(),
    };

    // 1. Screen.
    let mut screen = Vec::new();
    let (mut mid, mut high) = (Vec::new(), Vec::new());
    for w in 1..=walks {
        if mid.len() >= MID && high.len() >= HIGH {
            break;
        }
        let lanes = walk(w);
        let hits = sequential(&ctx, &lanes, w, Phase::Screen, screen_n, None);
        let h = hits.iter().filter(|h| **h).count() as u64;
        // 4..=16 of 20 and 19..=20 of 20, scaled to SCREEN.
        if (4 * screen_n..=16 * screen_n).contains(&(20 * h)) && mid.len() < MID {
            mid.push(w);
        } else if 20 * h >= 19 * screen_n && high.len() < HIGH {
            high.push(w);
        }
        eprintln!("screen walk {w}: {h}/{screen_n}");
        screen.push(json!({"walk": w, "hits": h, "runs": screen_n}));
    }
    std::fs::write(
        out.join("screen.json"),
        serde_json::to_string_pretty(&json!({"walks": screen, "mid": mid, "high": high})).unwrap(),
    )
    .unwrap();

    // 2-3. Reruns and the deletion.
    let mut programs = Vec::new();
    for (bin, w) in mid
        .iter()
        .map(|w| ("mid", *w))
        .chain(high.iter().map(|w| ("high", *w)))
    {
        let lanes = walk(w);
        let keep = out.join(format!("first-fail-{w}"));
        let one = sequential(&ctx, &lanes, w, Phase::One, reruns, Some(&keep));
        let four = concurrent(&ctx, &lanes, w, reruns);
        let (pick, seen) = if keep.exists() {
            pick_deletion(&keep, w)
        } else {
            (None, json!({"note": "no failing run at 1 worker"}))
        };
        let deleted = pick.map(|(lane, index)| {
            let mut shorter = lanes.clone();
            shorter[lane][0].inputs.remove(index);
            sequential(&ctx, &shorter, w, Phase::Deleted, reruns, None)
        });
        let rate = |h: &[bool]| h.iter().filter(|x| **x).count() as f64 / h.len().max(1) as f64;
        eprintln!(
            "walk {w} ({bin}): 1 worker {:.3}, 4 workers {:.3}, deleted {:?}",
            rate(&one),
            rate(&four),
            deleted.as_deref().map(rate)
        );
        programs.push(json!({
            "walk": w,
            "bin": bin,
            "lanes": lanes.iter().map(|l| l[0].inputs.iter().map(|i| json!({"action": i.action.name(), "args": i.action.args()})).collect::<Vec<_>>()).collect::<Vec<_>>(),
            "one": bits(&one),
            "four": bits(&four),
            "deletion": seen,
            "deleted": deleted.as_deref().map(bits),
        }));
        std::fs::write(
            out.join("gate2.json"),
            serde_json::to_string_pretty(&json!({"reruns": reruns, "programs": programs})).unwrap(),
        )
        .unwrap();
    }
}
