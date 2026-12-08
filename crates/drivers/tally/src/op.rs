//! `specs/tally/tally.spock`'s inputs, read from and written as the harness's [`Input`].

use harness::Input;
use serde_json::{Value, json};

/// A key of model `two_keys`.
pub const KEYS: [&str; 2] = ["A", "B"];

/// The spec's modulus.
pub const M: i64 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Incr(usize),
    Move(usize, usize),
    Sum,
}

impl Op {
    /// `Action::all()`'s seven inputs.
    pub fn all() -> Vec<Op> {
        let mut out = vec![Op::Incr(0), Op::Incr(1)];
        for a in 0..2 {
            for b in 0..2 {
                out.push(Op::Move(a, b));
            }
        }
        out.push(Op::Sum);
        out
    }

    pub fn of(input: &Input) -> Result<Op, String> {
        let key = |i: usize| -> Result<usize, String> {
            let k = input.args.get(i).and_then(Value::as_str).unwrap_or("");
            KEYS.iter()
                .position(|n| *n == k)
                .ok_or(format!("no key {k:?} in {input:?}"))
        };
        match input.action.as_str() {
            "State::incr" => Ok(Op::Incr(key(0)?)),
            "State::move" => Ok(Op::Move(key(0)?, key(1)?)),
            "State::sum" => Ok(Op::Sum),
            other => Err(format!("no action {other}")),
        }
    }

    pub fn input(self) -> Input {
        let (action, args) = match self {
            Op::Incr(k) => ("State::incr", json!([KEYS[k]])),
            Op::Move(a, b) => ("State::move", json!([KEYS[a], KEYS[b]])),
            Op::Sum => ("State::sum", json!([])),
        };
        Input {
            action: action.into(),
            args,
        }
    }

    /// Whether the model refuses it in every state (`move(k, k)`).
    pub fn refused(self) -> bool {
        matches!(self, Op::Move(a, b) if a == b)
    }
}

/// The fields a step shows: `incr` its key, `move` both keys, `sum` all of `v`.
pub fn shown_incr(k: usize, v: i64) -> Value {
    json!({ format!("v[{}]", KEYS[k]): v })
}

pub fn shown_move(from: usize, to: usize, f: i64, t: i64) -> Value {
    json!({ format!("v[{}]", KEYS[from]): f, format!("v[{}]", KEYS[to]): t })
}

pub fn shown_all(v: [i64; 2]) -> Value {
    json!({ "v": [[KEYS[0], v[0]], [KEYS[1], v[1]]] })
}

impl Op {
    /// The simulator's name (`sim/lanes_sim.py`): `iA`, `mAB`, `sum`.
    pub fn sim(self) -> String {
        match self {
            Op::Incr(k) => format!("i{}", KEYS[k]),
            Op::Move(a, b) => format!("m{}{}", KEYS[a], KEYS[b]),
            Op::Sum => "sum".into(),
        }
    }
}
