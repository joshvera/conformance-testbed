//! Labels every generated mutant of the job queue (`consensus::jobs_m`) and the relay
//! (`consensus::relay_m`) by exhaustive small-scope exploration with a hand-written oracle,
//! no harness and no spock (F0009, eval/quiescence/PREREG.md item 2).
//!
//! Every input sequence of length at most 6 over five inputs (three requests or jobs, one
//! step, a drain to idle), worker seeds 0..10. A mutant is, in this order: **crash** if a run
//! panics; **unsafe** if a step or an answer to an input breaks the hand reference; **busy**
//! if a drain passes 500 steps or one call loops forever (`mutant::spin`); **silent** if after a drain work is owed (a known job not
//! done; a pending request not retransmitted, or in flight, or in the server's inbox);
//! **equivalent** otherwise. Run with `cargo test -p consensus --release --test
//! label_mutants -- --ignored`; it writes `eval/quiescence/labels-{jobs,relay}.json`.

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use consensus::{jobs_m, mutant, relay_m};
use serde_json::{Value, json};

const LONGEST: usize = 6;
const SEEDS: u64 = 10;
const MOST: usize = 500;

#[derive(Clone, Copy, Debug)]
enum Op {
    Give(u8),
    Step,
    Drain,
}

/// What a run found, worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Label {
    Crash,
    Unsafe,
    Busy,
    Silent,
    Equivalent,
}

/// A system the oracle explores: its inputs, its steps and the reference's checks.
trait Explored {
    fn new(seed: u64) -> Self;
    /// Gives input `k`: `None` if the answer or the change breaks the reference.
    fn give(&mut self, k: u8) -> Option<()>;
    /// One step: `Some(true)` if it took one, `Some(false)` if idle, `None` if it broke the
    /// reference.
    fn step(&mut self) -> Option<bool>;
    /// Whether work is owed once idle.
    fn owes(&self) -> bool;
}

fn run<S: Explored>(seed: u64, ops: &[Op]) -> Label {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut s = S::new(seed);
        for op in ops {
            match op {
                Op::Give(k) => {
                    if s.give(*k).is_none() {
                        return Label::Unsafe;
                    }
                }
                Op::Step => {
                    if s.step().is_none() {
                        return Label::Unsafe;
                    }
                }
                Op::Drain => {
                    let mut steps = 0;
                    loop {
                        match s.step() {
                            None => return Label::Unsafe,
                            Some(false) => break,
                            Some(true) => steps += 1,
                        }
                        if steps > MOST {
                            return Label::Busy;
                        }
                    }
                    if s.owes() {
                        return Label::Silent;
                    }
                }
            }
        }
        Label::Equivalent
    }));
    // A mutant that never leaves a loop inside one call is busy, not crashed.
    outcome.unwrap_or_else(|panic| {
        if panic.downcast_ref::<&str>() == Some(&mutant::SPUN) { Label::Busy } else { Label::Crash }
    })
}

/// The worst label over every sequence and seed, and the first run that gave it.
fn label<S: Explored>(id: Option<u32>) -> (Label, Value) {
    let alphabet = [Op::Give(0), Op::Give(1), Op::Give(2), Op::Step, Op::Drain];
    let (mut worst, mut example) = (Label::Equivalent, Value::Null);
    let mut ops: Vec<Op> = Vec::new();
    // Every sequence, by length: an odometer over the alphabet.
    for len in 1..=LONGEST {
        let mut digits = vec![0usize; len];
        loop {
            ops.clear();
            ops.extend(digits.iter().map(|&d| alphabet[d]));
            for seed in 0..SEEDS {
                mutant::set(id);
                let got = run::<S>(seed, &ops);
                mutant::set(None);
                if got < worst {
                    worst = got;
                    example = json!({"seed": seed, "inputs": format!("{ops:?}")});
                }
            }
            let mut i = 0;
            while i < len {
                digits[i] += 1;
                if digits[i] < alphabet.len() {
                    break;
                }
                digits[i] = 0;
                i += 1;
            }
            if i == len {
                break;
            }
        }
    }
    (worst, example)
}

// ---- the job queue's reference ----

#[derive(Clone, Debug, PartialEq, Eq)]
struct Jobs {
    queue: BTreeSet<u8>,
    running: Option<u8>,
    backoff: BTreeSet<u8>,
    done: BTreeSet<u8>,
}

impl Jobs {
    fn of(w: &jobs_m::Worker) -> Jobs {
        Jobs {
            queue: w.queue(),
            running: w.running(),
            backoff: w.backoff().clone(),
            done: w.done().clone(),
        }
    }
    fn knows(&self, j: u8) -> bool {
        self.queue.contains(&j)
            || self.running == Some(j)
            || self.backoff.contains(&j)
            || self.done.contains(&j)
    }
}

impl Explored for jobs_m::Worker {
    fn new(seed: u64) -> Self {
        jobs_m::Worker::new(seed)
    }
    fn give(&mut self, j: u8) -> Option<()> {
        let before = Jobs::of(self);
        let took = self.enqueue(j);
        let mut want = before.clone();
        if !before.knows(j) {
            want.queue.insert(j);
        }
        (took != before.knows(j) && Jobs::of(self) == want).then_some(())
    }
    fn step(&mut self) -> Option<bool> {
        use jobs_m::Event::*;
        let before = Jobs::of(self);
        let Some(event) = jobs_m::Worker::step(self) else {
            return (Jobs::of(self) == before).then_some(false);
        };
        let mut want = before.clone();
        let legal = match event {
            Started(j) => {
                want.queue.remove(&j);
                want.running = Some(j);
                before.running.is_none() && before.queue.contains(&j)
            }
            Finished(j) => {
                want.running = None;
                want.done.insert(j);
                before.running == Some(j)
            }
            Failed(j) => {
                want.running = None;
                want.backoff.insert(j);
                before.running == Some(j)
            }
            Retried(j) => {
                want.backoff.remove(&j);
                want.queue.insert(j);
                before.backoff.contains(&j)
            }
        };
        (legal && Jobs::of(self) == want).then_some(true)
    }
    fn owes(&self) -> bool {
        let now = Jobs::of(self);
        !now.queue.is_empty() || now.running.is_some() || !now.backoff.is_empty()
    }
}

// ---- the relay's reference ----

#[derive(Clone, Debug, PartialEq, Eq)]
struct Client {
    pending: BTreeSet<u8>,
    done: BTreeSet<u8>,
    tries: Vec<u8>,
}

impl Client {
    fn of(r: &relay_m::Relay) -> Client {
        Client {
            pending: r.pending().clone(),
            done: r.done().clone(),
            tries: (0..3).map(|k| r.tries(k)).collect(),
        }
    }
}

impl Explored for relay_m::Relay {
    fn new(seed: u64) -> Self {
        relay_m::Relay::new(seed)
    }
    fn give(&mut self, k: u8) -> Option<()> {
        let before = Client::of(self);
        let known = before.pending.contains(&k) || before.done.contains(&k);
        let took = self.send(k);
        let mut want = before.clone();
        if !known {
            want.pending.insert(k);
        }
        (took != known && Client::of(self) == want).then_some(())
    }
    fn step(&mut self) -> Option<bool> {
        use relay_m::Event::*;
        let before = Client::of(self);
        let (flight, inbox) = (self.in_flight(), self.inbox());
        let Some(event) = relay_m::Relay::step(self) else {
            return (Client::of(self) == before).then_some(false);
        };
        let mut want = before.clone();
        let legal = match event {
            // The request reached the server: it was in flight or in its inbox.
            Replied(k) => {
                want.pending.remove(&k);
                want.done.insert(k);
                before.pending.contains(&k) && (flight.contains(&k) || inbox.contains(&k))
            }
            // Only a lost request is retransmitted, at most MOST_TRIES times.
            Retransmitted(k) => {
                want.tries[k as usize] += 1;
                before.pending.contains(&k)
                    && before.tries[k as usize] < relay_m::MOST_TRIES
                    && !flight.contains(&k)
                    && !inbox.contains(&k)
            }
        };
        (legal && Client::of(self) == want).then_some(true)
    }
    fn owes(&self) -> bool {
        let (flight, inbox) = (self.in_flight(), self.inbox());
        self.pending().iter().any(|k| {
            self.tries(*k) < relay_m::MOST_TRIES || flight.contains(k) || inbox.contains(k)
        })
    }
}

fn write<S: Explored>(name: &str, mutants: &[(u32, &str, u32, &str)]) {
    let (clean, example) = label::<S>(None);
    assert_eq!(clean, Label::Equivalent, "the clean {name} breaks the oracle: {example}");
    let labels: Vec<Value> = mutants
        .iter()
        .map(|&(id, kind, line, src)| {
            let (got, example) = label::<S>(Some(id));
            json!({"id": id, "kind": kind, "line": line, "src": src,
                   "label": format!("{got:?}").to_lowercase(), "example": example})
        })
        .collect();
    let out = json!({"module": name, "longest": LONGEST, "seeds": SEEDS, "mutants": labels});
    let path = format!("{}/../../eval/quiescence/labels-{name}.json", env!("CARGO_MANIFEST_DIR"));
    std::fs::write(&path, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
    for l in &labels {
        println!("{name} {:>2} {:<6} {:<10} {}", l["id"], l["kind"].as_str().unwrap(),
                 l["label"].as_str().unwrap(), l["src"].as_str().unwrap());
    }
}

#[test]
#[ignore = "the pre-registered labels; run by hand"]
fn label_every_mutant() {
    // Panics are labels here, not noise.
    std::panic::set_hook(Box::new(|_| {}));
    write::<jobs_m::Worker>("jobs", jobs_m::MUTANTS);
    write::<relay_m::Relay>("relay", relay_m::MUTANTS);
}
