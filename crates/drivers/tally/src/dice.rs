//! `dice` mode (DESIGN.md section 4.3): lanes in lock-step rounds, and a store that
//! serializes each round's lines itself with dice from fresh entropy, exactly as the
//! simulator's `store_round` (`sim/lanes_sim.py`): a uniformly random serial order;
//! `lost_incr` fires with `q[k]` in a round with two `incr(k)` (both read the old value, both
//! show and write `read + 1`); `torn_move` with `q_t` in a round with a `move` and a `sum`
//! (the `sum` sees `from` debited and `to` not credited); `dropped_write` with `eps` per
//! `incr` (shows `read + 1`, writes nothing). A conformance test of the real store, logs
//! and `spock trace` against the simulator's rates; not where the eval runs.

use std::sync::{Barrier, Mutex};

use harness::lanes::{Rig, Stepped};
use harness::{DriverError, Input, Rng};
use serde::Serialize;
use serde_json::{Value, json};

use crate::op::{M, Op, shown_all, shown_incr, shown_move};

/// The dice's probabilities.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Dice {
    pub q: [f64; 2],
    pub q_t: f64,
    pub eps: f64,
}

/// One round's draws, for debugging; no shrinker reads them.
#[derive(Clone, Debug, Serialize)]
struct Drawn {
    round: usize,
    /// The round's lines, by lane, in the serial order drawn.
    order: Vec<usize>,
    lost_incr: bool,
    torn_move: bool,
    /// Lanes whose `incr` dropped its write.
    drops: Vec<usize>,
}

struct Round {
    ops: Vec<Option<Op>>,
    results: Vec<Option<Stepped>>,
    v: [i64; 2],
    rounds: usize,
    drawn: Vec<Drawn>,
}

pub struct DiceRig {
    dice: Dice,
    gate: Barrier,
    round: Mutex<Round>,
    rng: Mutex<Rng>,
}

impl DiceRig {
    pub fn new(k: usize, dice: Dice) -> DiceRig {
        DiceRig {
            dice,
            gate: Barrier::new(k),
            round: Mutex::new(Round {
                ops: vec![None; k],
                results: vec![None; k],
                v: [0, 0],
                rounds: 0,
                drawn: Vec::new(),
            }),
            rng: Mutex::new(Rng::fresh()),
        }
    }

    /// Every lane's part of a round: put the input (or none), wait for all, let one lane
    /// serialize the round, wait again, take the result.
    fn submit(&self, lane: usize, op: Option<Op>) -> Option<Stepped> {
        self.round.lock().unwrap().ops[lane] = op;
        if self.gate.wait().is_leader() {
            let mut r = self.round.lock().unwrap();
            let mut rng = self.rng.lock().unwrap();
            serialize(&mut r, &self.dice, &mut rng);
        }
        self.gate.wait();
        let out = self.round.lock().unwrap().results[lane].take();
        // Nobody reads `results` before every lane has taken its own.
        self.gate.wait();
        out
    }
}

fn serialize(r: &mut Round, dice: &Dice, rng: &mut Rng) {
    let k = r.ops.len();
    r.results = vec![None; k];
    // The round's lines, in lane order; a refused input is no line.
    let mut ln: Vec<(usize, Op)> = Vec::new();
    for lane in 0..k {
        match r.ops[lane].take() {
            Some(op) if op.refused() => {
                r.results[lane] = Some(Stepped::Refused("same key".into()));
            }
            Some(op) => ln.push((lane, op)),
            None => {}
        }
    }
    let mut order: Vec<usize> = (0..ln.len()).collect();
    rng.shuffle(&mut order);
    let racy = ln.len() == 2 && ln[0].1 == ln[1].1 && matches!(ln[0].1, Op::Incr(_));
    let tornable = ln.len() == 2
        && ln.iter().any(|(_, o)| *o == Op::Sum)
        && ln.iter().any(|(_, o)| matches!(o, Op::Move(..)));
    let fire = racy && {
        let Op::Incr(key) = ln[0].1 else {
            unreachable!()
        };
        rng.unit() < dice.q[key]
    };
    let torn = tornable && rng.unit() < dice.q_t;
    let drops: Vec<bool> = ln
        .iter()
        .map(|(_, o)| matches!(o, Op::Incr(_)) && rng.unit() < dice.eps)
        .collect();
    let v = &mut r.v;
    let mut shown: Vec<Option<Value>> = vec![None; ln.len()];
    if fire {
        let Op::Incr(key) = ln[0].1 else {
            unreachable!()
        };
        let read = v[key];
        for s in shown.iter_mut() {
            *s = Some(shown_incr(key, (read + 1) % M));
        }
        if !drops.iter().all(|d| *d) {
            v[key] = (read + 1) % M;
        }
    } else if torn {
        let mi = ln
            .iter()
            .position(|(_, o)| matches!(o, Op::Move(..)))
            .unwrap();
        let Op::Move(x, y) = ln[mi].1 else {
            unreachable!()
        };
        let mut mid = *v;
        mid[x] = (mid[x] + M - 1) % M;
        shown[1 - mi] = Some(shown_all(mid));
        v[x] = (v[x] + M - 1) % M;
        v[y] = (v[y] + 1) % M;
        shown[mi] = Some(shown_move(x, y, v[x], v[y]));
    } else {
        for &i in &order {
            shown[i] = Some(match ln[i].1 {
                Op::Incr(key) => {
                    let n = (v[key] + 1) % M;
                    if !drops[i] {
                        v[key] = n;
                    }
                    shown_incr(key, n)
                }
                Op::Move(x, y) => {
                    v[x] = (v[x] + M - 1) % M;
                    v[y] = (v[y] + 1) % M;
                    shown_move(x, y, v[x], v[y])
                }
                Op::Sum => shown_all(*v),
            });
        }
    }
    for (i, (lane, _)) in ln.iter().enumerate() {
        r.results[*lane] = Some(Stepped::Took(shown[i].take().unwrap()));
    }
    r.drawn.push(Drawn {
        round: r.rounds,
        order: order.iter().map(|&i| ln[i].0).collect(),
        lost_incr: fire,
        torn_move: torn,
        drops: ln
            .iter()
            .zip(&drops)
            .filter(|(_, d)| **d)
            .map(|((lane, _), _)| *lane)
            .collect(),
    });
    r.rounds += 1;
}

impl Rig for DiceRig {
    fn step(&self, lane: usize, input: &Input) -> Result<Stepped, DriverError> {
        let op = Op::of(input)?;
        Ok(self
            .submit(lane, Some(op))
            .expect("a lane with an input gets a result"))
    }

    fn idle(&self, lane: usize) {
        self.submit(lane, None);
    }

    fn observe(&self) -> Result<Value, DriverError> {
        let v = self.round.lock().unwrap().v;
        Ok(json!({"v": [["A", v[0]], ["B", v[1]]]}))
    }

    fn record(&self) -> Value {
        let r = self.round.lock().unwrap();
        let fired: Vec<Value> = r
            .drawn
            .iter()
            .flat_map(|d| {
                let mut f = Vec::new();
                if d.lost_incr {
                    f.push(json!({"bug": "lost_incr", "round": d.round}));
                }
                if d.torn_move {
                    f.push(json!({"bug": "torn_move", "round": d.round}));
                }
                for lane in &d.drops {
                    f.push(json!({"bug": "dropped_write", "round": d.round, "lane": lane}));
                }
                f
            })
            .collect();
        json!({"fired": fired, "dice": r.drawn})
    }
}
