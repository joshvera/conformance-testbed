//! Gate 2 of the flaky-target design (DESIGN.md rev 6, section 7), for any lane target: do
//! reruns of one failing program behave like independent draws, does load change their
//! rate, and does deleting an input that precedes the failing line leave the rate
//! comparable? `scripts/lane_gate2.py` computes the statistics from what [`gate2`] writes.
//!
//! 1. Screen walks `1..=walks` with `screen` runs each; keep 10 with a rate in 0.2-0.8 and
//!    up to 5 at 0.95 or more.
//! 2. Each kept program: `reruns` runs at 1 worker, in order, and `reruns` at 4 workers.
//! 3. From the program's first hit at 1 worker, delete one taken lane input, picked by seed,
//!    that is not a failing line and precedes every failing line by the clocks (an earlier
//!    line of the same lane, or lane `b`'s own count `j <= x.clock[b]`); every lane line
//!    precedes a barrier failure. Rerun the shorter program `reruns` times at 1 worker.
//!
//! A run gets a delay seed, `program * 1_000_000 + phase * 100_000 + i`, so no two runs share
//! one; a rig that draws fresh entropy ignores it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::Rng;
use crate::lanes::{LaneRun, LineRec, Program};

const MID: usize = 10;
const HIGH: usize = 5;
const WORKERS: usize = 4;

/// What [`gate2`] runs.
pub struct Gate2<'a> {
    pub out: PathBuf,
    /// Walk seeds to screen, at most.
    pub walks: u64,
    pub reruns: u64,
    pub screen: u64,
    pub walk: &'a (dyn Fn(u64) -> Program + Sync),
    /// One run of a program with a delay seed, its files under the folder.
    pub run: &'a (dyn Fn(&Program, u64, &Path) -> Result<LaneRun, String> + Sync),
    /// Whether a run is a hit (fails with the bug under test).
    pub hit: &'a (dyn Fn(&LaneRun) -> bool + Sync),
}

#[derive(Clone, Copy)]
enum Phase {
    Screen = 1,
    One = 2,
    Four = 3,
    Deleted = 4,
}

fn seed(program: u64, phase: Phase, i: u64) -> u64 {
    program * 1_000_000 + phase as u64 * 100_000 + i
}

fn bits(hits: &[bool]) -> String {
    hits.iter().map(|h| if *h { '1' } else { '0' }).collect()
}

impl Gate2<'_> {
    fn once(&self, p: &Program, seed: u64, dir: &Path) -> (bool, LaneRun) {
        let run = (self.run)(p, seed, dir).unwrap_or_else(|e| panic!("run failed: {e}"));
        ((self.hit)(&run), run)
    }

    /// `n` runs at 1 worker; the first hit's run.
    fn sequential(
        &self,
        p: &Program,
        w: u64,
        phase: Phase,
        n: u64,
    ) -> (Vec<bool>, Option<LaneRun>) {
        let dir = self.out.join("scratch");
        let mut first = None;
        let hits = (0..n)
            .map(|i| {
                let (hit, run) = self.once(p, seed(w, phase, i), &dir);
                if hit && first.is_none() {
                    let keep = self.out.join(format!("first-hit-{w}"));
                    let _ = std::fs::remove_dir_all(&keep);
                    copy_dir(&dir, &keep);
                    first = Some(run);
                }
                hit
            })
            .collect();
        (hits, first)
    }

    fn concurrent(&self, p: &Program, w: u64, n: u64) -> Vec<bool> {
        let hits = Mutex::new(vec![false; n as usize]);
        let next = Mutex::new(0u64);
        std::thread::scope(|s| {
            for k in 0..WORKERS {
                let (hits, next) = (&hits, &next);
                s.spawn(move || {
                    let dir = self.out.join(format!("scratch-w{k}"));
                    loop {
                        let i = {
                            let mut n0 = next.lock().unwrap();
                            *n0 += 1;
                            *n0 - 1
                        };
                        if i >= n {
                            break;
                        }
                        let (hit, _) = self.once(p, seed(w, Phase::Four, i), &dir);
                        hits.lock().unwrap()[i as usize] = hit;
                    }
                });
            }
        });
        hits.into_inner().unwrap()
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
    }
}

/// Section 7's deletion: the (lane, input index) to delete from a hit's run, and what the
/// choice saw.
pub fn pick_deletion(run: &LaneRun, program_seed: u64) -> (Option<(usize, usize)>, Value) {
    let failing: Vec<&LineRec> = run.failing_lines();
    let precedes = |y: &LineRec| {
        failing.iter().all(|x| {
            if y.lane == x.lane {
                y.line < x.line
            } else {
                y.clock[y.lane] <= x.clock[y.lane]
            }
        })
    };
    let candidates: Vec<&LineRec> = run
        .lanes
        .lines
        .iter()
        .filter(|y| !failing.iter().any(|x| x.lane == y.lane && x.line == y.line))
        .filter(|y| precedes(y))
        .collect();
    let mut seen = json!({
        "failure": run.failure,
        "failing": failing,
        "candidates": candidates.iter().map(|y| json!({"lane": y.lane, "line": y.line})).collect::<Vec<_>>(),
    });
    if candidates.is_empty() {
        return (None, seen);
    }
    let y = candidates[Rng::new(program_seed * 31 + 7).below(candidates.len() as u64) as usize];
    seen["deleted"] = json!({"lane": y.lane, "line": y.line, "index": y.index});
    (Some((y.lane, y.index)), seen)
}

/// Runs gate 2; writes `out/screen.json` and `out/gate2.json`, and returns the programs kept.
pub fn gate2(g: &Gate2) -> Vec<Value> {
    std::fs::create_dir_all(&g.out).unwrap();
    let mut screen = Vec::new();
    let (mut mid, mut high) = (Vec::new(), Vec::new());
    for w in 1..=g.walks {
        if mid.len() >= MID && high.len() >= HIGH {
            break;
        }
        let p = (g.walk)(w);
        let (hits, _) = g.sequential(&p, w, Phase::Screen, g.screen);
        let h = hits.iter().filter(|h| **h).count() as u64;
        // 4..=16 of 20 and 19..=20 of 20, scaled to `screen`.
        if (4 * g.screen..=16 * g.screen).contains(&(20 * h)) && mid.len() < MID {
            mid.push(w);
        } else if 20 * h >= 19 * g.screen && high.len() < HIGH {
            high.push(w);
        }
        eprintln!("screen walk {w}: {h}/{}", g.screen);
        screen.push(json!({"walk": w, "hits": h, "runs": g.screen}));
    }
    std::fs::write(
        g.out.join("screen.json"),
        serde_json::to_string_pretty(&json!({"walks": screen, "mid": mid, "high": high})).unwrap(),
    )
    .unwrap();
    let mut programs = Vec::new();
    for (bin, w) in mid
        .iter()
        .map(|w| ("mid", *w))
        .chain(high.iter().map(|w| ("high", *w)))
    {
        let p = (g.walk)(w);
        let (one, first) = g.sequential(&p, w, Phase::One, g.reruns);
        let four = g.concurrent(&p, w, g.reruns);
        let (pick, seen) = match &first {
            Some(run) => pick_deletion(run, w),
            None => (None, json!({"note": "no hit at 1 worker"})),
        };
        let deleted = pick.map(|(lane, index)| {
            let mut shorter = p.clone();
            shorter[lane].remove(index);
            g.sequential(&shorter, w, Phase::Deleted, g.reruns).0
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
            "lanes": p,
            "one": bits(&one),
            "four": bits(&four),
            "deletion": seen,
            "deleted": deleted.as_deref().map(bits),
        }));
        std::fs::write(
            g.out.join("gate2.json"),
            serde_json::to_string_pretty(&json!({"reruns": g.reruns, "programs": programs}))
                .unwrap(),
        )
        .unwrap();
    }
    programs
}
