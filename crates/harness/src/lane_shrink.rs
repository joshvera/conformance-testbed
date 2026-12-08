//! Shrinking a failing lane program (flaky-target DESIGN.md rev 6, section 3) under a
//! pluggable acceptance rule, as the simulator's `lanes_eval.py` does: the same operations
//! for every rule, which differ only in when a candidate counts as still failing.
//!
//! Operations, repeated until a pass changes nothing: (b) truncate after the accepting run's
//! failing line ([`lanes::truncate`]); (r) delete one round, the same index in every lane,
//! from the back; (d) delete one input, from the back, round-robin over lanes. A candidate
//! with no input left is skipped. Every rule caches its answer per candidate; an accepted
//! candidate becomes the program truncated at its first hit's failing line.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::Signature;
use crate::lanes::{self, LaneRun, Mode, Program};

/// When a candidate is accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Rule {
    /// One run, cached: today's rule.
    A0,
    /// A0, then 4 more searches with the cache cleared.
    A0k5,
    /// Up to 5 tries; after a hit, 1 hit in up to 5 runs of the truncated candidate.
    R5_1,
    /// Bombadil's calibration (3 runs of the truncated original; tries and confirmations
    /// from its rate), continuing as R5_1 when it gets 0 hits.
    A1nb,
}

impl Rule {
    pub const ALL: [Rule; 4] = [Rule::A0, Rule::A0k5, Rule::R5_1, Rule::A1nb];

    /// The rule for lane runs: R5_1, adopted by the flaky-target design's step 5a (800
    /// originals, clauses (a) and (b) passed; Josh, Dec 8). Calibration (A1nb) is dropped:
    /// gate 2 found a deletion shifts a candidate's rate through timing alone, and step 5b
    /// was not run. A1nb stays for experiments only.
    pub const DEFAULT: Rule = Rule::R5_1;

    pub fn name(self) -> &'static str {
        match self {
            Rule::A0 => "A0",
            Rule::A0k5 => "A0k5",
            Rule::R5_1 => "R5_1",
            Rule::A1nb => "A1nb",
        }
    }

    pub fn parse(name: &str) -> Option<Rule> {
        Rule::ALL.into_iter().find(|r| r.name() == name)
    }

    fn searches(self) -> usize {
        if self == Rule::A0k5 { 5 } else { 1 }
    }
}

/// Which operation made a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Round,
    Input,
}

/// A shrink's result.
#[derive(Clone, Debug, Serialize)]
pub struct Shrunk {
    pub rule: Rule,
    /// The original after (b).
    pub start: Program,
    pub fin: Program,
    /// Runs of the system, calibration and confirmations included.
    pub runs: usize,
    /// Candidates tried and accepted, per operation.
    pub tried: BTreeMap<Op, usize>,
    pub accepted: BTreeMap<Op, usize>,
    /// A1nb's calibration: hits of 3, and the tries and confirmation hits it set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calibration: Option<(usize, usize, usize)>,
}

/// The program's length in inputs.
pub fn length(p: &Program) -> usize {
    p.iter().map(Vec::len).sum()
}

struct Shrinker<'a, F> {
    run: &'a mut F,
    target: Signature,
    mode: Mode,
    /// Tries, and hits needed in confirmation (0: none).
    t: usize,
    h: usize,
    runs: usize,
    cache: HashMap<Program, Option<Program>>,
}

impl<F: FnMut(&Program) -> Result<LaneRun, String>> Shrinker<'_, F> {
    /// One run: whether it failed with the target signature, and the program truncated at
    /// its failing line.
    fn sig(&mut self, p: &Program) -> Result<(bool, Program), String> {
        let run = (self.run)(p)?;
        self.runs += 1;
        let hit = run
            .failure
            .as_ref()
            .is_some_and(|f| f.signature == self.target);
        Ok((
            hit,
            if hit {
                lanes::truncate(p, &run, self.mode)
            } else {
                p.clone()
            },
        ))
    }

    fn accept(&mut self, c: &Program) -> Result<Option<Program>, String> {
        if let Some(r) = self.cache.get(c) {
            return Ok(r.clone());
        }
        let mut res = None;
        for _ in 0..self.t {
            let (hit, q) = self.sig(c)?;
            if !hit {
                continue;
            }
            if self.h == 0 {
                res = Some(q);
            } else {
                let (mut hits, mut n) = (0, 0);
                while n < 5 {
                    n += 1;
                    hits += self.sig(&q)?.0 as usize;
                    if hits >= self.h {
                        res = Some(q.clone());
                        break;
                    }
                    if n - hits > 5 - self.h {
                        break;
                    }
                }
            }
            break;
        }
        self.cache.insert(c.clone(), res.clone());
        Ok(res)
    }

    fn search(
        &mut self,
        mut p: Program,
        tried: &mut BTreeMap<Op, usize>,
        accepted: &mut BTreeMap<Op, usize>,
    ) -> Result<Program, String> {
        let rounds = |p: &Program| p.iter().map(Vec::len).max().unwrap_or(0);
        let mut changed = true;
        while changed {
            changed = false;
            let mut i = rounds(&p);
            while i > 0 {
                i -= 1;
                let c: Program = p
                    .iter()
                    .map(|l| {
                        l.iter()
                            .enumerate()
                            .filter(|(j, _)| *j != i)
                            .map(|(_, x)| x.clone())
                            .collect()
                    })
                    .collect();
                if length(&c) == 0 {
                    continue;
                }
                *tried.entry(Op::Round).or_default() += 1;
                if let Some(q) = self.accept(&c)? {
                    *accepted.entry(Op::Round).or_default() += 1;
                    p = q;
                    changed = true;
                    i = i.min(rounds(&p));
                }
            }
            let mut i = rounds(&p);
            while i > 0 {
                i -= 1;
                for lane in 0..p.len() {
                    if i >= p[lane].len() {
                        continue;
                    }
                    let mut c = p.clone();
                    c[lane].remove(i);
                    if length(&c) == 0 {
                        continue;
                    }
                    *tried.entry(Op::Input).or_default() += 1;
                    if let Some(q) = self.accept(&c)? {
                        *accepted.entry(Op::Input).or_default() += 1;
                        p = q;
                        changed = true;
                        i = i.min(rounds(&p));
                        break;
                    }
                }
            }
        }
        Ok(p)
    }
}

/// Shrinks `program`, whose failing run is `failed`, under `rule`, re-running candidates
/// with `run`. A run counts as a hit when it fails with `failed`'s signature.
pub fn shrink<F: FnMut(&Program) -> Result<LaneRun, String>>(
    program: &Program,
    failed: &LaneRun,
    mode: Mode,
    rule: Rule,
    run: &mut F,
) -> Result<Shrunk, String> {
    let target = failed
        .failure
        .as_ref()
        .ok_or("the original run passed")?
        .signature
        .clone();
    let start = lanes::truncate(program, failed, mode);
    let (t, h) = match rule {
        Rule::A0 | Rule::A0k5 => (1, 0),
        Rule::R5_1 | Rule::A1nb => (5, 1),
    };
    let mut s = Shrinker {
        run,
        target,
        mode,
        t,
        h,
        runs: 0,
        cache: HashMap::new(),
    };
    let mut calibration = None;
    if rule == Rule::A1nb {
        let hits = (0..3)
            .map(|_| s.sig(&start).map(|(hit, _)| hit as usize))
            .sum::<Result<usize, String>>()?;
        if hits > 0 {
            let r = hits as f64 / 3.0;
            s.t = if r >= 1.0 {
                1
            } else {
                ((0.1f64.ln() / (1.0 - r).ln()).ceil() as usize).clamp(1, 5)
            };
            s.h = ((0.25 * r * 5.0).ceil() as usize).clamp(1, 5);
        }
        calibration = Some((hits, s.t, s.h));
    }
    let (mut tried, mut accepted) = (BTreeMap::new(), BTreeMap::new());
    let mut p = start.clone();
    for _ in 0..rule.searches() {
        s.cache.clear();
        p = s.search(p, &mut tried, &mut accepted)?;
    }
    Ok(Shrunk {
        rule,
        start,
        fin: p,
        runs: s.runs,
        tried,
        accepted,
        calibration,
    })
}
