//! Shrinking a failing input to a short one that shows the same bug and is still a
//! behavior of the model.
//!
//! A case is a prefix of inputs and a trigger: the input that showed the discrepancy, either
//! the next step or a probe tried after the prefix. Shrinking only deletes from the prefix.
//! Every candidate is first replayed in the model alone, as an inputs-only trace (the
//! observed initial state, then each input's action and arguments with no state); only a
//! candidate the model takes goes to the implementation, and it is kept only if the
//! implementation fails with the same signature ([`crate::Failure::signature`]). A kept
//! candidate is cut again at its own trigger, as a deletion can make the bug show sooner.
//!
//! Variants (`cargo xtask shrink --variant`):
//! - `delete`, the default: delete one input at a time from the back, until a whole pass
//!   deletes none (the result is 1-minimal: deleting any one input loses the bug or the
//!   model's behavior);
//! - `jump`, opt-in: the model jump, then `delete`, until neither shortens the case. `spock
//!   reach` gives, for each place in the prefix, a shortest behavior of the model to a state
//!   the rest of the prefix (and a trigger step) replays from; each prefix shortened that way
//!   is a candidate, shortest first. On Paxos and Multi-Paxos it ends at `delete`'s lengths
//!   at about 1.6 times the cost, so it isn't the default;
//! - `best`, what a pin is shrunk with, once per bug: `delete`, and `delete` repairing (a
//!   candidate the model doesn't take is repaired by dropping each input it disables, instead
//!   of rejected), keeping the shorter; then normalized: deleting two neighbouring inputs at
//!   once, and replacing one input with another input of the model, or renaming an argument
//!   value throughout (then deleting again), kept when the case gets shorter, or as short and
//!   earlier in the order the inputs are listed in (`Action::all()`'s order).
//!
//! A candidate that fails with another signature is not kept as this case, but it is not
//! lost either: the first one of each other signature is returned as a slipped case
//! ([`Shrunk::slipped`]), which [`walks`] shrinks and pins as a bug of its own.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Failure, Input, Run, Signature, Target, Traced, Verdict, Witness};

/// A failing input: the prefix to shrink, and the trigger that shows the bug after it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Case {
    pub prefix: Vec<Input>,
    pub trigger: Input,
    /// Whether the trigger is a probe after the prefix, rather than its next step.
    pub probe: bool,
}

impl Case {
    /// The case a failure on `inputs` shows: the inputs before its trigger, and the trigger.
    pub fn of(inputs: &[Input], failure: &Failure) -> Case {
        Case {
            prefix: inputs[..failure.at.min(inputs.len())].to_vec(),
            trigger: failure.trigger.clone(),
            probe: failure.probe,
        }
    }

    /// The inputs the replay takes as steps: the prefix, and the trigger unless it's a probe.
    pub fn steps(&self) -> Vec<Input> {
        let mut steps = self.prefix.clone();
        if !self.probe {
            steps.push(self.trigger.clone());
        }
        steps
    }

    /// The case's inputs as a pinned case writes them, the trigger last.
    pub fn pin(&self) -> Value {
        let mut all = self.prefix.clone();
        all.push(self.trigger.clone());
        Value::Array(
            all.iter()
                .map(|i| json!({"action": i.action, "args": i.args}))
                .collect(),
        )
    }

    pub fn len(&self) -> usize {
        self.prefix.len() + 1
    }

    /// The prefix, then the trigger.
    pub fn steps_with_trigger(&self) -> Vec<Input> {
        let mut inputs = self.prefix.clone();
        inputs.push(self.trigger.clone());
        inputs
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    Delete,
    Jump,
    Best,
}

impl Variant {
    pub const ALL: [Variant; 3] = [Variant::Delete, Variant::Jump, Variant::Best];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Delete => "delete",
            Variant::Jump => "jump",
            Variant::Best => "best",
        }
    }

    pub fn parse(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }

    /// The shrinker a test uses unless told otherwise. `jump` reached the same lengths on
    /// every Paxos and Multi-Paxos case at about 1.6 times the cost. A case about to be
    /// pinned is shrunk with `best` instead, once per bug.
    pub const DEFAULT: Variant = Variant::Delete;
}

/// What shrinking a case cost and found.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Stats {
    /// Candidates proposed, counting each once.
    pub candidates: usize,
    /// Candidates the model didn't take (after repair, if any).
    pub invalid: usize,
    /// Candidates the implementation replayed.
    pub replays: usize,
    /// Replayed candidates that failed with another signature: slippage avoided.
    pub other_bug: usize,
    /// Replayed candidates that passed.
    pub passed: usize,
    /// `spock trace` runs.
    pub trace_calls: usize,
    /// `spock reach` runs (the model jump), and the jumps kept.
    pub reach_calls: usize,
    pub jumps: usize,
    pub seconds: f64,
    /// For `best`: the shorter of `delete` and `delete` repairing, before normalizing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_normalizing: Option<usize>,
}

impl Stats {
    fn add(&mut self, o: &Stats) {
        self.candidates += o.candidates;
        self.invalid += o.invalid;
        self.replays += o.replays;
        self.other_bug += o.other_bug;
        self.passed += o.passed;
        self.trace_calls += o.trace_calls;
        self.reach_calls += o.reach_calls;
        self.jumps += o.jumps;
    }
}

/// A shrunk case, a nearby passing input if one was seen, and the read that tells them apart.
#[derive(Clone, Debug, Serialize)]
pub struct Shrunk {
    pub case: Case,
    pub failure: Failure,
    /// An input one deletion from the case's that the model takes and the implementation
    /// passes, if the last pass met one.
    pub pass: Option<Vec<Input>>,
    pub stats: Stats,
    /// Candidates that failed with another signature: the first of each, cut at its own
    /// trigger. Another bug the input also shows, kept rather than dropped.
    #[serde(skip)]
    pub slipped: Vec<(Case, Failure)>,
}

/// Whether `inputs` after `init` is a behavior of `model`: `Ok(None)` when it is (and pins
/// one state at each line), or the 0-based index of the first input it doesn't take.
pub fn valid(
    spec: &Path,
    model: &str,
    init: &Value,
    inputs: &[Input],
) -> Result<Option<usize>, String> {
    let mut run = Run::new(init);
    for input in inputs {
        run.step(input, &json!({}));
    }
    match crate::trace(spec, model, &run)? {
        Traced::Matches { most } if most <= 1 => Ok(None),
        Traced::Matches { most } => Err(format!(
            "the inputs leave the model in {most} states at once; shrinking needs each input to pin one"
        )),
        Traced::Diverges { line, .. } => Ok(Some(line.saturating_sub(2))),
        // An invariant failing on the model's own behavior is the model's problem.
        Traced::Violated { name, .. } => Err(format!("the model's own behavior violates {name}")),
    }
}

/// A candidate's outcome: the cut case if it showed the bug, and the inputs that passed if it
/// passed.
type Tried = (Option<(Case, Failure)>, Option<Vec<Input>>);

/// The shrinking of one case against one implementation.
pub struct Shrinker<'a, T: Target> {
    pub spec: &'a Path,
    pub model: &'a str,
    /// The implementation's initial observation, the first line of every run.
    pub init: Value,
    pub make: &'a dyn Fn() -> T,
    pub strict: bool,
    pub variant: Variant,
    /// Repair a candidate the model doesn't take by dropping each input it disables, instead
    /// of rejecting it (inside `best`).
    pub repair: bool,
    /// `spock reach --max-distinct` for the model jump.
    pub reach_max: Option<u64>,
    /// Print each candidate tried.
    pub debug: bool,
    signature: Signature,
    stats: Stats,
    slipped: Vec<(Case, Failure)>,
    /// Each candidate tried (prefix, then trigger): the cut case if it showed the bug, and
    /// if it passed, the inputs that passed (after repair, which can drop some).
    tried: HashMap<Vec<Input>, Tried>,
    pass: Option<Vec<Input>>,
}

impl<'a, T: Target> Shrinker<'a, T> {
    pub fn new(
        spec: &'a Path,
        model: &'a str,
        make: &'a dyn Fn() -> T,
        strict: bool,
        variant: Variant,
        failure: &Failure,
    ) -> Self {
        Shrinker {
            spec,
            model,
            init: make().observe().expect("observe the initial state"),
            make,
            strict,
            variant,
            repair: false,
            reach_max: None,
            debug: false,
            signature: failure.signature(),
            stats: Stats::default(),
            slipped: vec![],
            tried: HashMap::new(),
            pass: None,
        }
    }

    /// The same shrinker, repairing candidates the model doesn't take.
    pub fn repairing(mut self) -> Self {
        self.repair = true;
        self
    }

    /// The same shrinker, with `plan`'s reach budget and debugging.
    pub fn planned(mut self, plan: &Plan) -> Self {
        self.reach_max = plan.reach_max;
        self.debug = plan.debug;
        self
    }

    /// Replays `case` against a fresh implementation: its failure, if any.
    pub fn replay(&mut self, case: &Case) -> Result<Verdict, String> {
        self.stats.replays += 1;
        let witness = Witness {
            action: String::new(),
            inputs: case.steps(),
            probe: case.probe.then(|| case.trigger.clone()),
        };
        let mut seen = Default::default();
        let before = crate::trace_calls();
        let verdict = crate::replay(
            self.spec,
            self.model,
            (self.make)(),
            &witness,
            &[],
            self.strict,
            &mut seen,
        );
        self.stats.trace_calls += crate::trace_calls() - before;
        Ok(verdict?)
    }

    /// The case with `prefix`, if it shows the same bug: then cut at its own trigger.
    fn test(
        &mut self,
        prefix: Vec<Input>,
        trigger: &Case,
    ) -> Result<Option<(Case, Failure)>, String> {
        let mut candidate = Case {
            prefix,
            trigger: trigger.trigger.clone(),
            probe: trigger.probe,
        };
        let mut key = candidate.steps_with_trigger();
        if candidate.probe {
            key.push(Input {
                action: "(probe)".into(),
                args: Value::Null,
            });
        }
        if let Some((known, passed)) = self.tried.get(&key).cloned() {
            if passed.is_some() && self.pass.is_none() {
                self.pass = passed;
            }
            return Ok(known);
        }
        self.stats.candidates += 1;
        // The model must take the prefix, and the trigger when it's a step.
        loop {
            let steps = candidate.steps();
            let before = crate::trace_calls();
            let verdict = valid(self.spec, self.model, &self.init, &steps);
            self.stats.trace_calls += crate::trace_calls() - before;
            match verdict? {
                None => break,
                Some(i) if self.repair && i < candidate.prefix.len() => {
                    candidate.prefix.remove(i);
                }
                // A trigger step the model no longer takes: the last input before it is the
                // trigger now (the signature decides whether that's the same bug).
                Some(_) if self.repair && !candidate.probe => match candidate.prefix.pop() {
                    Some(last) => candidate.trigger = last,
                    None => {
                        self.stats.invalid += 1;
                        self.tried.insert(key, (None, None));
                        return Ok(None);
                    }
                },
                Some(_) => {
                    self.stats.invalid += 1;
                    self.tried.insert(key, (None, None));
                    return Ok(None);
                }
            }
        }
        let passed_before = self.stats.passed;
        let verdict = self.replay(&candidate)?;
        let last = match &verdict {
            Verdict::Fail(f) => f.signature().key(),
            Verdict::Pass => "pass".into(),
            Verdict::Unsupported { .. } => "unsupported".into(),
        };
        let cut = |f: &Failure| {
            let steps = candidate.steps();
            let mut cut = Case::of(&steps, f);
            if f.probe {
                cut.prefix = steps[..f.at.min(steps.len())].to_vec();
            }
            cut
        };
        let found = match verdict {
            Verdict::Fail(f) if f.signature() == self.signature => Some((cut(&f), f)),
            Verdict::Fail(f) => {
                self.stats.other_bug += 1;
                let other = f.signature();
                if !self.slipped.iter().any(|(_, s)| s.signature() == other) {
                    self.slipped.push((cut(&f), f));
                }
                None
            }
            // The driver can't run the candidate: it shows nothing either way.
            Verdict::Unsupported { .. } => None,
            Verdict::Pass => {
                self.stats.passed += 1;
                if self.pass.is_none() {
                    // Repair may have moved the trigger to an earlier input: then the passing
                    // input ends there, and is replayed as steps.
                    self.pass = Some(candidate.steps_with_trigger());
                }
                None
            }
        };
        let passed = (found.is_none() && self.stats.passed > passed_before)
            .then(|| candidate.steps_with_trigger());
        if self.debug {
            eprintln!(
                "    try {:?} probe={} -> {:?} {}",
                candidate
                    .steps_with_trigger()
                    .iter()
                    .map(|i| format!("{}{}", i.action, i.args))
                    .collect::<Vec<_>>(),
                candidate.probe,
                found.as_ref().map(|(c, _)| c.len()),
                last
            );
        }
        self.tried.insert(key, (found.clone(), passed));
        Ok(found)
    }

    /// Deletes one input at a time from the back until a pass deletes none.
    fn delete(&mut self, mut case: Case, mut failure: Failure) -> Result<(Case, Failure), String> {
        loop {
            self.pass = None;
            let mut changed = false;
            let mut i = case.prefix.len();
            while i > 0 {
                i -= 1;
                let mut prefix = case.prefix.clone();
                prefix.remove(i);
                if let Some((c, f)) = self.test(prefix, &case)? {
                    case = c;
                    failure = f;
                    changed = true;
                    i = i.min(case.prefix.len());
                }
            }
            if !changed {
                return Ok((case, failure));
            }
        }
    }

    /// The model jump: asks the model (`spock reach`), for each place in the prefix, for a
    /// shortest behavior to a state the rest of the prefix (and a trigger step) replays from,
    /// and tries each prefix shortened that way, shortest first. The model takes every such
    /// candidate; the implementation may not fail on it, as its state can differ where the
    /// model's doesn't, so each is replayed like any other. Again until no jump is kept.
    fn jump(&mut self, mut case: Case, mut failure: Failure) -> Result<(Case, Failure), String> {
        loop {
            let prefix = case.prefix.clone();
            let steps = case.steps();
            self.stats.reach_calls += 1;
            let paths = reach(self.spec, self.model, &steps, self.reach_max)?;
            let mut candidates: Vec<Vec<Input>> = paths
                .into_iter()
                .take(prefix.len() + 1)
                .enumerate()
                .filter_map(|(i, path)| {
                    let mut c = path?;
                    c.extend_from_slice(&prefix[i..]);
                    (c.len() < prefix.len()).then_some(c)
                })
                .collect();
            candidates.sort_by_key(Vec::len);
            let mut once = std::collections::HashSet::new();
            candidates.retain(|c| once.insert(c.clone()));
            let mut jumped = false;
            for c in candidates {
                if let Some((cut, f)) = self.test(c, &case)? {
                    (case, failure) = (cut, f);
                    self.stats.jumps += 1;
                    jumped = true;
                    break;
                }
            }
            if !jumped {
                return Ok((case, failure));
            }
        }
    }

    /// `jump`, then `delete`, until neither changes the case.
    fn jump_delete(
        &mut self,
        mut case: Case,
        mut failure: Failure,
    ) -> Result<(Case, Failure), String> {
        loop {
            let len = case.len();
            (case, failure) = self.jump(case, failure)?;
            (case, failure) = self.delete(case, failure)?;
            if case.len() == len {
                return Ok((case, failure));
            }
        }
    }

    /// Normalizes a shrunk case: deletes neighbouring pairs, and replaces one input with each
    /// of `alternatives` (then deletes again), keeping a change that makes the case shorter,
    /// or as short and earlier in `alternatives`' order. Until nothing changes.
    fn normalize(
        &mut self,
        mut case: Case,
        mut failure: Failure,
        alternatives: &[Input],
    ) -> Result<(Case, Failure), String> {
        let rank = |c: &Case| -> Vec<usize> {
            c.steps_with_trigger()
                .iter()
                .map(|i| {
                    alternatives
                        .iter()
                        .position(|a| a == i)
                        .unwrap_or(usize::MAX)
                })
                .collect()
        };
        let better = |c: &Case, than: &Case| {
            c.len() < than.len() || (c.len() == than.len() && rank(c) < rank(than))
        };
        'rounds: loop {
            // A probe trigger taken as a step instead.
            if case.probe {
                let candidate = Case {
                    probe: false,
                    ..case.clone()
                };
                if let Some((c, f)) = self.test(candidate.prefix.clone(), &candidate)? {
                    // As long or shorter, and once a step it stays one.
                    let (c, f) = self.delete(c, f)?;
                    if c.len() <= case.len() {
                        (case, failure) = (c, f);
                        continue 'rounds;
                    }
                }
            }
            for i in (1..case.prefix.len()).rev() {
                let mut prefix = case.prefix.clone();
                prefix.drain(i - 1..=i);
                if let Some((c, f)) = self.test(prefix, &case)? {
                    let (c, f) = self.delete(c, f)?;
                    (case, failure) = (c, f);
                    continue 'rounds;
                }
            }
            // Rename an argument value throughout the case, as replacing one input at a time
            // can't when the bug needs the same value in several inputs.
            let values = |inputs: &[Input]| -> Vec<Value> {
                let mut vs: Vec<Value> = vec![];
                for i in inputs {
                    for v in i.args.as_array().into_iter().flatten() {
                        if !vs.contains(v) {
                            vs.push(v.clone());
                        }
                    }
                }
                vs
            };
            let all = values(alternatives);
            for from in values(&case.steps_with_trigger()) {
                for to in all.iter().filter(|to| **to != from) {
                    // Only to a value every argument position holding `from` can take.
                    let fits = case.steps_with_trigger().iter().all(|i| {
                        i.args
                            .as_array()
                            .into_iter()
                            .flatten()
                            .enumerate()
                            .all(|(k, v)| {
                                *v != from
                                    || alternatives
                                        .iter()
                                        .any(|a| a.action == i.action && a.args.get(k) == Some(to))
                            })
                    });
                    if !fits {
                        continue;
                    }
                    let rename = |i: &Input| Input {
                        action: i.action.clone(),
                        args: match i.args.as_array() {
                            Some(a) => Value::Array(
                                a.iter()
                                    .map(|v| if *v == from { to.clone() } else { v.clone() })
                                    .collect(),
                            ),
                            None => i.args.clone(),
                        },
                    };
                    let candidate = Case {
                        prefix: case.prefix.iter().map(rename).collect(),
                        trigger: rename(&case.trigger),
                        probe: case.probe,
                    };
                    let Some((c, f)) = self.test(candidate.prefix.clone(), &candidate)? else {
                        continue;
                    };
                    let (c, f) = self.delete(c, f)?;
                    if better(&c, &case) {
                        (case, failure) = (c, f);
                        continue 'rounds;
                    }
                }
            }
            for i in 0..case.len() {
                let current = case.steps_with_trigger()[i].clone();
                for alt in alternatives {
                    if *alt == current {
                        continue;
                    }
                    let mut candidate = case.clone();
                    if i < case.prefix.len() {
                        candidate.prefix[i] = alt.clone();
                    } else if alt.action == current.action {
                        candidate.trigger = alt.clone();
                    } else {
                        continue;
                    }
                    let Some((c, f)) = self.test(candidate.prefix.clone(), &candidate)? else {
                        continue;
                    };
                    let (c, f) = self.delete(c, f)?;
                    if better(&c, &case) {
                        (case, failure) = (c, f);
                        continue 'rounds;
                    }
                }
            }
            return Ok((case, failure));
        }
    }

    /// `best`: `delete`, and `delete` repairing, the shorter kept, then normalized over
    /// `alternatives`.
    #[allow(clippy::too_many_arguments)]
    pub fn shrink_best(
        spec: &'a Path,
        model: &'a str,
        make: &'a dyn Fn() -> T,
        strict: bool,
        case: Case,
        failure: Failure,
        alternatives: &[Input],
        plan: &Plan,
    ) -> Result<Shrunk, String> {
        let started = Instant::now();
        let mut stats = Stats::default();
        let mut slipped: Vec<(Case, Failure)> = vec![];
        let mut keep = |stats: &mut Stats, s: &Shrunk| {
            stats.add(&s.stats);
            for (c, f) in &s.slipped {
                if !slipped.iter().any(|(_, g)| g.signature() == f.signature()) {
                    slipped.push((c.clone(), f.clone()));
                }
            }
        };
        let mut best: Option<Shrunk> = None;
        for repair in [false, true] {
            let mut s =
                Shrinker::new(spec, model, make, strict, Variant::Delete, &failure).planned(plan);
            s.repair = repair;
            let s = s.shrink(case.clone(), failure.clone())?;
            keep(&mut stats, &s);
            if best.as_ref().is_none_or(|b| s.case.len() < b.case.len()) {
                best = Some(s);
            }
        }
        let best = best.expect("a variant ran");
        // Normalizing repairs: a swap or rename that disables a later input drops it, rather
        // than losing the candidate (a smaller capacity disables the put that filled it).
        let mut n = Shrinker::new(spec, model, make, strict, Variant::Delete, &failure)
            .planned(plan)
            .repairing();
        let (case, failure) = n.normalize(best.case.clone(), best.failure.clone(), alternatives)?;
        let mut shrunk = n.shrink(case, failure)?;
        keep(&mut stats, &shrunk);
        stats.before_normalizing = Some(best.case.len());
        // The passing input should be one edit from this case: a deletion or a replacement.
        // `repair`'s neighbour can drop several inputs (deleting one disabled the trigger);
        // it stays only when no one-edit neighbour passes.
        let one_edit = |p: &Option<Vec<Input>>| {
            p.as_ref()
                .is_some_and(|p| crate::pin::one_edit(&shrunk.case.steps_with_trigger(), p))
        };
        if !one_edit(&shrunk.pass) {
            let mut p = Shrinker::new(spec, model, make, strict, Variant::Delete, &shrunk.failure)
                .planned(plan);
            if let Some(found) = p.nearest_pass(&shrunk.case, alternatives)? {
                shrunk.pass = Some(found);
            }
            stats.add(&p.stats);
        }
        stats.seconds = started.elapsed().as_secs_f64();
        shrunk.stats = stats;
        shrunk.slipped = slipped;
        Ok(shrunk)
    }

    /// A passing input one edit from `case`, when shrinking met none one deletion away:
    /// each single deletion from the prefix, then each single replacement of a prefix input
    /// with one of `alternatives`, from the back, the first the model takes and the
    /// implementation passes. The trigger stays: the pair differs before it.
    pub fn nearest_pass(
        &mut self,
        case: &Case,
        alternatives: &[Input],
    ) -> Result<Option<Vec<Input>>, String> {
        self.pass = None;
        for i in (0..case.prefix.len()).rev() {
            let mut prefix = case.prefix.clone();
            prefix.remove(i);
            self.test(prefix, case)?;
            if self.pass.is_some() {
                return Ok(self.pass.take());
            }
        }
        for i in (0..case.prefix.len()).rev() {
            for alt in alternatives {
                if *alt == case.prefix[i] {
                    continue;
                }
                let mut prefix = case.prefix.clone();
                prefix[i] = alt.clone();
                self.test(prefix, case)?;
                if self.pass.is_some() {
                    return Ok(self.pass.take());
                }
            }
        }
        Ok(None)
    }

    /// Shrinks `case`, which fails with `failure`, with `delete` or `jump` (`best` shrinks
    /// through [`Shrinker::shrink_best`]; here it deletes).
    pub fn shrink(mut self, case: Case, failure: Failure) -> Result<Shrunk, String> {
        let started = Instant::now();
        let (case, failure) = match self.variant {
            Variant::Delete | Variant::Best => self.delete(case, failure)?,
            Variant::Jump => self.jump_delete(case, failure)?,
        };
        // The result must still fail the same way on a fresh run.
        match self.replay(&case)? {
            Verdict::Fail(f) if f.signature() == self.signature => {}
            other => return Err(format!("the shrunk case doesn't reproduce: {other}")),
        }
        self.stats.seconds = started.elapsed().as_secs_f64();
        Ok(Shrunk {
            case,
            failure,
            pass: self.pass.take(),
            stats: self.stats,
            slipped: self.slipped,
        })
    }
}

/// `spock walk --json`: a seeded random walk through `model`, as inputs, and the steps
/// (1-based) whose input the model also takes to another state.
pub fn walk(
    spec: &Path,
    model: &str,
    seed: u64,
    steps: u32,
) -> Result<(Vec<Input>, Vec<usize>), String> {
    walk_weighted(spec, model, seed, steps, &[])
}

/// `walk` with `--weight ACTION=N` for each of `weights` (unlisted actions weigh 1).
pub fn walk_weighted(
    spec: &Path,
    model: &str,
    seed: u64,
    steps: u32,
    weights: &[(String, u32)],
) -> Result<(Vec<Input>, Vec<usize>), String> {
    let out = std::process::Command::new(crate::spock())
        .args([
            "walk",
            "--json",
            "--model",
            model,
            "--seed",
            &seed.to_string(),
            "--steps",
            &steps.to_string(),
        ])
        .args(
            weights
                .iter()
                .flat_map(|(a, n)| ["--weight".to_string(), format!("{a}={n}")]),
        )
        // No weights means uniform picks here: spock's own default walk derives W60
        // weights per call, which costs a calibration and changes the walks.
        // `SPOCK_WALK_ARGS`, when set, replaces that flag (a Spock without `--uniform`, or
        // weights for every walk of a run).
        .args(match std::env::var("SPOCK_WALK_ARGS") {
            Ok(extra) => extra.split_whitespace().map(str::to_string).collect::<Vec<_>>(),
            Err(_) => weights.is_empty().then(|| "--uniform".to_string()).into_iter().collect(),
        })
        .arg(spec)
        .output()
        .map_err(|e| format!("running spock walk: {e}"))?;
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock walk printed no JSON ({e}): {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    if !report["refused"].is_null() {
        return Err(format!(
            "spock walk refused: {}",
            report["refused"]["message"]
        ));
    }
    let trace = report["trace"]
        .as_array()
        .ok_or_else(|| format!("no walk: {report}"))?;
    let ambiguous = report["ambiguous"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i.as_u64().map(|i| i as usize))
        .collect();
    let inputs = trace
        .iter()
        .filter_map(|step| {
            Some(Input {
                action: step["action"].as_str()?.to_string(),
                args: step["args"].clone(),
            })
        })
        .collect();
    Ok((inputs, ambiguous))
}

/// `spock reach`: for each place in `inputs` (0 before the first input), a shortest
/// behavior of the model to a state the inputs from there on replay from, as inputs; `None`
/// where the search stopped first (at `max` distinct states).
pub fn reach(
    spec: &Path,
    model: &str,
    inputs: &[Input],
    max: Option<u64>,
) -> Result<Vec<Option<Vec<Input>>>, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("reach-{}-{n}.json", std::process::id()));
    let pinned: Vec<Value> = inputs
        .iter()
        .map(|i| json!({"action": i.action, "args": i.args}))
        .collect();
    std::fs::write(&file, Value::Array(pinned).to_string()).map_err(|e| format!("{e}"))?;
    let mut cmd = std::process::Command::new(crate::spock());
    cmd.args(["reach", "--json", "--model", model, "--inputs"])
        .arg(&file);
    if let Some(max) = max {
        cmd.args(["--max-distinct", &max.to_string()]);
    }
    let out = cmd
        .arg(spec)
        .output()
        .map_err(|e| format!("running spock reach: {e}"));
    let _ = std::fs::remove_file(&file);
    let out = out?;
    let report: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "spock reach printed no JSON ({e}): {}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    // 0: every place reached; 20 (17 before spock moved it to the budget code): the budget
    // stopped the search, and the rest are null.
    match out.status.code() {
        Some(0 | 17 | 20) => {}
        code => {
            return Err(format!(
                "spock reach exited {code:?}: {}",
                if report["refused"].is_null() {
                    &report
                } else {
                    &report["refused"]
                }
            ));
        }
    }
    if report["replayed"].as_u64() != Some(inputs.len() as u64) {
        return Err(format!(
            "spock reach replayed {} of {} inputs",
            report["replayed"],
            inputs.len()
        ));
    }
    let paths = report["paths"]
        .as_array()
        .ok_or("spock reach printed no paths")?;
    Ok(paths
        .iter()
        .map(|path| {
            Some(
                path.as_array()?
                    .iter()
                    .filter_map(|step| {
                        Some(Input {
                            action: step["action"].as_str()?.to_string(),
                            args: step["args"].clone(),
                        })
                    })
                    .collect(),
            )
        })
        .collect())
}

/// What `walks` does: which seeds, how long, how many failing walks to shrink, and how.
///
/// `cargo xtask shrink` takes these as typed flags and hands them to a driver's test as JSON
/// in `$SHRINK_PLAN`, the one variable the harness reads ([`Plan::from_env`]); an unknown
/// field or value there is an error, not a default.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Plan {
    /// The walks' seeds, `seeds.0..seeds.1`.
    pub seeds: (u64, u64),
    pub steps: u32,
    /// The most failing walks to shrink.
    pub shrink: usize,
    pub variants: Vec<Variant>,
    pub strict: bool,
    /// Probe every input in every `probe_every`th state of a walk, and its last (0: never).
    pub probe_every: usize,
    /// Where to pin shrunk cases ([`crate::pin`]): each bug (signature) is shrunk once more
    /// with `best`, from the first walk that shows it, and written there.
    pub pins: Option<std::path::PathBuf>,
    /// The most bugs to pin.
    pub pin_max: usize,
    /// Fresh replays of a pinned case (and its passing input) recorded in its read.
    pub reliability: usize,
    /// `spock reach --max-distinct` for the model jump.
    pub reach_max: Option<u64>,
    /// The model to walk, where a driver offers more than one (Multi-Paxos: `three_ballots`).
    pub model: Option<String>,
    /// Where [`emit`] writes the records (JSON lines); stderr when unset.
    pub out: Option<std::path::PathBuf>,
    /// Print each candidate tried.
    pub debug: bool,
}

impl Default for Plan {
    fn default() -> Plan {
        Plan {
            seeds: (1, 41),
            steps: 60,
            shrink: 5,
            variants: vec![Variant::DEFAULT],
            strict: true,
            probe_every: 1,
            pins: None,
            pin_max: usize::MAX,
            reliability: 3,
            reach_max: None,
            model: None,
            out: None,
            debug: false,
        }
    }
}

impl Plan {
    /// The variable `cargo xtask` hands a plan to a driver's test in.
    pub const VAR: &'static str = "SHRINK_PLAN";

    /// The plan in `$SHRINK_PLAN`, or the default one. Panics on a plan it can't read, so a
    /// typo is an error rather than a default.
    pub fn from_env() -> Plan {
        match std::env::var(Plan::VAR) {
            Ok(text) => serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("${}: {e}: {text}", Plan::VAR)),
            Err(std::env::VarError::NotPresent) => Plan::default(),
            Err(e) => panic!("${}: {e}", Plan::VAR),
        }
    }

    /// The plan as `$SHRINK_PLAN` holds it.
    pub fn to_env(&self) -> String {
        serde_json::to_string(self).expect("a plan serializes")
    }
}

/// Walks `model` with each seed of `plan`, replays each walk's inputs against a fresh
/// implementation, and shrinks the first `plan.shrink` failing walks with each variant.
/// Returns one JSON record per walk (`"kind": "walk"`), per shrink (`"kind": "shrunk"`), per
/// pin (`"kind": "pin"`) and per slipped case (`"kind": "slipped"`): a candidate that failed
/// with another signature, which is pinned too when pinning.
pub fn walks<T: Target>(
    spec: &Path,
    model: &str,
    make: &dyn Fn() -> T,
    probes: &[Input],
    plan: &Plan,
) -> Result<Vec<Value>, String> {
    let model = plan.model.as_deref().unwrap_or(model);
    let mut records = vec![];
    let mut shrunk = 0;
    let mut pinned = std::collections::BTreeSet::new();
    for seed in plan.seeds.0..plan.seeds.1 {
        let (inputs, ambiguous) = walk(spec, model, seed, plan.steps)?;
        if !ambiguous.is_empty() {
            // A replay can't pin the model to one state there, so neither can a shrink.
            eprintln!(
                "walk {seed:<4} {:>3} steps  ambiguous at {ambiguous:?}",
                inputs.len()
            );
            records.push(json!({"kind": "walk", "seed": seed, "length": inputs.len(), "signature": null, "ambiguous": ambiguous}));
            continue;
        }
        let witness = Witness {
            action: format!("walk {seed}"),
            inputs: inputs.clone(),
            probe: None,
        };
        let mut seen = Default::default();
        let (every, last) = (plan.probe_every, inputs.len());
        let probe_at = |k: usize| every > 0 && (k % every == 0 || k == last);
        let verdict = crate::replay_probing(
            spec,
            model,
            make(),
            &witness,
            probes,
            plan.strict,
            &mut seen,
            &probe_at,
        )?;
        let failure = match &verdict {
            Verdict::Pass | Verdict::Unsupported { .. } => None,
            Verdict::Fail(f) => Some(f.clone()),
        };
        eprintln!("walk {seed:<4} {:>3} steps  {verdict}", inputs.len());
        records.push(json!({
            "kind": "walk",
            "seed": seed,
            "length": inputs.len(),
            "signature": failure.as_ref().map(Failure::signature),
        }));
        let Some(failure) = failure else { continue };
        let found = |case: &Case, via: Option<&Signature>| {
            json!({
                "spec": spec_name(spec),
                "model": model,
                "seed": seed,
                "steps": plan.steps,
                "probe_every": plan.probe_every,
                "strict": plan.strict,
                "walk": inputs.len(),
                "truncated": case.len(),
                "variant": "best",
                "slipped_from": via,
            })
        };
        // The cases to pin from this walk: its own, then any another bug slipped to.
        let mut queue = vec![(Case::of(&inputs, &failure), failure.clone(), None)];
        while let Some((case, f, via)) = queue.pop() {
            let Some(root) = &plan.pins else { break };
            if pinned.len() >= plan.pin_max || !pinned.insert(f.signature()) {
                continue;
            }
            let record = match pin(
                spec,
                model,
                make,
                probes,
                plan,
                &case,
                &f,
                found(&case, via.as_ref()),
                root,
            ) {
                Ok((s, w)) => {
                    eprintln!(
                        "  pinned    {:>3} -> {:>2} inputs{}: {}",
                        case.len(),
                        s.case.len(),
                        if s.pass.is_some() {
                            ", with a passing input"
                        } else {
                            ""
                        },
                        w.summary()
                    );
                    for (c, g) in &s.slipped {
                        records.push(json!({"kind": "slipped", "seed": seed, "from": f.signature(), "signature": g.signature(), "length": c.len()}));
                        queue.push((c.clone(), g.clone(), Some(f.signature())));
                    }
                    json!({"kind": "pin", "seed": seed, "signature": f.signature(), "length": s.case.len(), "pin": w.json()})
                }
                Err(e) => {
                    eprintln!("  pin       error: {e}");
                    json!({"kind": "pin", "seed": seed, "signature": f.signature(), "error": e})
                }
            };
            records.push(record);
        }
        if shrunk >= plan.shrink || plan.variants.is_empty() {
            continue;
        }
        shrunk += 1;
        for &variant in &plan.variants {
            let case = Case::of(&inputs, &failure);
            let result = if variant == Variant::Best {
                Shrinker::shrink_best(
                    spec,
                    model,
                    make,
                    plan.strict,
                    case,
                    failure.clone(),
                    probes,
                    plan,
                )
            } else {
                Shrinker::new(spec, model, make, plan.strict, variant, &failure)
                    .planned(plan)
                    .shrink(case, failure.clone())
            };
            let record = match result {
                Ok(s) => {
                    eprintln!(
                        "  {:<9} {:>3} -> {:>2} inputs, {} candidates, {} trace calls, {:.1}s{}",
                        variant.name(),
                        inputs.len(),
                        s.case.len(),
                        s.stats.candidates,
                        s.stats.trace_calls,
                        s.stats.seconds,
                        if s.pass.is_some() {
                            ", with a passing neighbour"
                        } else {
                            ""
                        }
                    );
                    for (c, g) in &s.slipped {
                        records.push(json!({"kind": "slipped", "seed": seed, "variant": variant, "from": s.failure.signature(), "signature": g.signature(), "length": c.len(), "case": c.pin()}));
                    }
                    json!({
                        "kind": "shrunk",
                        "seed": seed,
                        "variant": variant,
                        "walk": inputs.len(),
                        "truncated": failure.at + 1,
                        "length": s.case.len(),
                        "signature": s.failure.signature(),
                        "fields": s.failure.fields,
                        "case": s.case.pin(),
                        "pass": s.pass.as_ref().map(|p| p.iter().map(|i| json!({"action": i.action, "args": i.args})).collect::<Vec<_>>()),
                        "stats": s.stats,
                    })
                }
                Err(e) => {
                    eprintln!("  {:<9} error: {e}", variant.name());
                    json!({"kind": "shrunk", "seed": seed, "variant": variant, "error": e})
                }
            };
            records.push(record);
        }
    }
    Ok(records)
}

/// `spec` from its `specs/` folder on, as the read records it.
fn spec_name(spec: &Path) -> String {
    let text = spec.to_string_lossy().replace('\\', "/");
    match text.rfind("/specs/") {
        Some(i) => text[i + 1..].to_string(),
        None => text,
    }
}

/// Shrinks the failing `case` with `best`, replays the result and its passing input
/// `plan.reliability` times each, and pins them under `root`.
#[allow(clippy::too_many_arguments)]
fn pin<T: Target>(
    spec: &Path,
    model: &str,
    make: &dyn Fn() -> T,
    probes: &[Input],
    plan: &Plan,
    case: &Case,
    failure: &Failure,
    found: Value,
    root: &Path,
) -> Result<(Shrunk, crate::pin::Written), String> {
    let s = Shrinker::shrink_best(
        spec,
        model,
        make,
        plan.strict,
        case.clone(),
        failure.clone(),
        probes,
        plan,
    )?;
    let signature = s.failure.signature();
    let mut case_failed = 0;
    let mut pass_passed = 0;
    let pass_case = s.pass.as_ref().and_then(|p| {
        let (trigger, prefix) = p.split_last()?;
        Some(Case {
            prefix: prefix.to_vec(),
            trigger: trigger.clone(),
            probe: s.case.probe,
        })
    });
    for _ in 0..plan.reliability {
        if let Verdict::Fail(f) = crate::pin::replay(spec, model, make, plan.strict, &s.case)? {
            case_failed += usize::from(f.signature() == signature);
        }
        if let Some(p) = &pass_case
            && crate::pin::replay(spec, model, make, plan.strict, p)? == Verdict::Pass
        {
            pass_passed += 1;
        }
    }
    if case_failed < plan.reliability {
        return Err(format!(
            "the shrunk case failed the same way on {case_failed} of {} fresh replays",
            plan.reliability
        ));
    }
    if pass_case.is_some() && pass_passed < plan.reliability {
        return Err(format!(
            "the passing input passed on {pass_passed} of {} fresh replays",
            plan.reliability
        ));
    }
    let read = crate::pin::read(
        &s,
        found,
        plan.reliability,
        case_failed,
        pass_case.is_some().then_some(pass_passed),
    );
    let written = crate::pin::write(root, &s, &read)?;
    Ok((s, written))
}

/// The shortest inputs the model takes on which the implementation fails, by breadth-first
/// search over `inputs` up to `max` long: the ground truth a shrunk case is scored against.
/// Only small models: the search tries every behavior up to the shortest failing one, with
/// two `spock trace` calls each. The record has every failing input of the shortest length.
pub fn shortest<T: Target>(
    spec: &Path,
    model: &str,
    make: &dyn Fn() -> T,
    inputs: &[Input],
    max: usize,
) -> Result<Value, String> {
    let start = Instant::now();
    let init = make().observe()?;
    let (mut frontier, mut tried) = (vec![Vec::<Input>::new()], 0);
    for length in 1..=max {
        let (mut next, mut failing) = (vec![], vec![]);
        for prefix in &frontier {
            for input in inputs {
                let mut candidate = prefix.clone();
                candidate.push(input.clone());
                tried += 1;
                if valid(spec, model, &init, &candidate)?.is_some() {
                    continue;
                }
                let witness = Witness {
                    action: String::new(),
                    inputs: candidate.clone(),
                    probe: None,
                };
                let mut seen = Default::default();
                match crate::replay(spec, model, make(), &witness, &[], false, &mut seen)? {
                    Verdict::Pass => next.push(candidate),
                    Verdict::Unsupported { .. } => {}
                    Verdict::Fail(f) => failing.push(json!({
                        "case": candidate.iter().map(|i| json!({"action": i.action, "args": i.args})).collect::<Vec<_>>(),
                        "signature": f.signature(),
                    })),
                }
            }
        }
        if !failing.is_empty() {
            eprintln!(
                "shortest: {length} inputs, {} cases, {tried} tried",
                failing.len()
            );
            return Ok(json!({
                "kind": "shortest",
                "length": length,
                "cases": failing,
                "tried": tried,
                "seconds": start.elapsed().as_secs_f64(),
            }));
        }
        frontier = next;
    }
    Ok(json!({"kind": "shortest", "length": null, "max": max, "tried": tried}))
}

/// Writes `records` as JSON lines to the plan's `out` ([`Plan::from_env`]), or stderr when
/// unset.
pub fn emit(records: &[Value]) {
    let lines: String = records.iter().map(|r| format!("{r}\n")).collect();
    match Plan::from_env().out {
        Some(path) => {
            std::fs::write(&path, lines).unwrap_or_else(|e| panic!("write {}: {e}", path.display()))
        }
        None => eprint!("{lines}"),
    }
}

#[cfg(test)]
mod plan_tests {
    use super::{Plan, Variant};

    #[test]
    fn delete_is_the_default_and_jump_and_best_are_the_others() {
        assert_eq!(Variant::DEFAULT, Variant::Delete);
        assert_eq!(Plan::default().variants, vec![Variant::Delete]);
        assert_eq!(Variant::parse("jump"), Some(Variant::Jump));
        assert_eq!(Variant::parse("ddmin"), None);
    }

    #[test]
    fn a_plan_round_trips_and_refuses_unknown_fields_and_values() {
        let plan = Plan {
            seeds: (3, 9),
            variants: vec![Variant::Jump, Variant::Best],
            reach_max: Some(1000),
            ..Plan::default()
        };
        let back: Plan = serde_json::from_str(&plan.to_env()).unwrap();
        assert_eq!(back.to_env(), plan.to_env());
        assert!(serde_json::from_str::<Plan>(r#"{"seeds": [1, 2], "stepz": 3}"#).is_err());
        assert!(serde_json::from_str::<Plan>(r#"{"variants": ["ddmin"]}"#).is_err());
        // Missing fields take the defaults.
        let partial: Plan = serde_json::from_str(r#"{"steps": 7}"#).unwrap();
        assert_eq!((partial.steps, partial.seeds), (7, (1, 41)));
    }
}
