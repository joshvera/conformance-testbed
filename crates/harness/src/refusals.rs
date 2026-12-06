//! Strict refusal checks under hidden actions: every candidate verdict for one refused probe,
//! side by side with the ground truth (spock-testgen's refusals-testbed-design.md, §4).
//!
//! A model with hidden actions has a twin with none (`lossy` and `lossy_visible`, say). One
//! execution gives two logs: the model's, which leaves hidden steps out, and the twin's,
//! which keeps every step. On the twin, fully observed, "the model enables this refused input
//! here" is exact, so it is the truth (A0) every other arm is scored against:
//!
//! - A1, naive: today's strict trick on the model's log. `spock trace` lets hidden steps come
//!   before the probed line, so a match means "enabled after some hidden steps".
//! - A2, `Session::enabled` (spock `goal-check`): steps each raw candidate of the last line
//!   with hidden steps first. With every field observed the raw set is one state, so it is
//!   A1's question; it has no CLI, and here it is A1's answer.
//! - A2d, direct: enabled in the raw set with no hidden steps first, which is the state at
//!   the last logged line, asked on the twin.
//! - A3, closure: enabled in every state of the hidden closure of the last logged line (fail),
//!   in some (inconclusive), or none (pass). The closure is found on the implementation, by
//!   trying every hidden input on clones of it as of that line, and each step is checked as
//!   a twin step; the engine's closure would be the model's, which is the same here because
//!   no seeded bug touches a hidden step. A1's answer must equal "some", which is checked.
//! - A4, static: a hand-written footprint table. When no hidden action writes a field the
//!   input's guards read, A1 is exact and A4 gives its answer; otherwise inconclusive.
//! - A5, lints alone: strict mode refused under hidden actions, so every refusal passes.
//!
//! Each refused probe is one record, so a table is a fold over records.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};

use crate::{Applied, DriverError, Input, Run, Target, Verdict, check};

/// One arm's verdict on a refused probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Pass,
    Fail,
    Inconclusive,
}

impl Answer {
    /// Fail when the input is enabled in all `of` states, pass when in none.
    fn must(enabled: usize, of: usize) -> Answer {
        if enabled == 0 {
            Answer::Pass
        } else if enabled == of {
            Answer::Fail
        } else {
            Answer::Inconclusive
        }
    }

    fn fail_if(matched: bool) -> Answer {
        if matched { Answer::Fail } else { Answer::Pass }
    }
}

/// Where a probe is tried: directly after a logged line (P0), or after hidden steps the log
/// doesn't show (P1), as in production logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Point {
    P0,
    P1,
}

/// Field-grain footprints, written by hand from the spec.
pub struct Footprints {
    /// Each guard of each action, with the fields it reads: its `require`s, and the domains
    /// `next` draws its arguments from.
    pub guards: &'static [(&'static str, &'static str, &'static [&'static str])],
    /// The fields each action writes.
    pub writes: &'static [(&'static str, &'static [&'static str])],
    /// The fields each coverage goal reads.
    pub goals: &'static [(&'static str, &'static [&'static str])],
}

/// A guard lint's warning.
#[derive(Clone, Debug, Serialize)]
pub struct Lint {
    pub kind: &'static str,
    pub subject: String,
    pub fields: Vec<&'static str>,
}

impl Footprints {
    /// G: every field a guard of `action` reads.
    pub fn reads(&self, action: &str) -> BTreeSet<&'static str> {
        self.guards
            .iter()
            .filter(|(a, _, _)| *a == action)
            .flat_map(|(_, _, f)| f.iter().copied())
            .collect()
    }

    /// W: every field the `hidden` actions write.
    pub fn hidden_writes(&self, hidden: &[String]) -> BTreeSet<&'static str> {
        self.writes
            .iter()
            .filter(|(a, _)| hidden.iter().any(|h| h == a))
            .flat_map(|(_, f)| f.iter().copied())
            .collect()
    }

    /// RFD0017's rule: a refusal of `action` is decided exactly by the naive check when no
    /// hidden action writes a field its guards read.
    pub fn exact(&self, action: &str, hidden: &[String]) -> bool {
        self.reads(action).is_disjoint(&self.hidden_writes(hidden))
    }

    fn writers(&self, field: &str) -> Vec<&'static str> {
        self.writes
            .iter()
            .filter(|(_, f)| f.contains(&field))
            .map(|(a, _)| *a)
            .collect()
    }

    /// The two lints RFD0017 Q3(b) proposes: a guard no action writes (constant), and a goal
    /// whose fields only hidden actions write.
    pub fn lints(&self, hidden: &[String]) -> Vec<Lint> {
        let mut out = vec![];
        for (action, guard, fields) in self.guards {
            if fields.iter().all(|f| self.writers(f).is_empty()) {
                out.push(Lint {
                    kind: "constant guard",
                    subject: format!("{action}#{guard}"),
                    fields: fields.to_vec(),
                });
            }
        }
        for (goal, fields) in self.goals {
            let writers: BTreeSet<_> = fields.iter().flat_map(|f| self.writers(f)).collect();
            if !writers.is_empty() && writers.iter().all(|w| hidden.iter().any(|h| h == w)) {
                out.push(Lint {
                    kind: "goal only hidden steps reach",
                    subject: goal.to_string(),
                    fields: fields.to_vec(),
                });
            }
        }
        out
    }
}

/// One execution, logged twice: the model's log leaves hidden steps out, and its twin keeps
/// every step.
#[derive(Clone)]
pub struct Execution<T> {
    pub target: T,
    pub log: Run,
    pub twin: Run,
    /// The target, and the twin, as of the last line `log` shows.
    last: T,
    last_twin: Run,
    /// Hidden steps since that line.
    pub since: Vec<Input>,
}

impl<T: Target> Execution<T> {
    pub fn new(target: T) -> Result<Self, DriverError> {
        let run = Run::new(&target.observe()?);
        Ok(Execution {
            last: target.clone(),
            last_twin: run.clone(),
            target,
            log: run.clone(),
            twin: run,
            since: vec![],
        })
    }

    /// Applies `input`; a hidden step goes to the twin only. A step the system doesn't take
    /// changes nothing here.
    pub fn step(&mut self, input: &Input, hidden: bool) -> Result<Applied, DriverError> {
        let applied = self.target.apply(input)?;
        if applied != Applied::Took {
            return Ok(applied);
        }
        let observed = self.target.observe()?;
        self.twin.step(input, &observed);
        if hidden {
            self.since.push(input.clone());
        } else {
            self.log.step(input, &observed);
            self.last = self.target.clone();
            self.last_twin = self.twin.clone();
            self.since.clear();
        }
        Ok(Applied::Took)
    }

    pub fn point(&self) -> Point {
        if self.since.is_empty() {
            Point::P0
        } else {
            Point::P1
        }
    }
}

/// What an arm spent: `spock` runs, and their wall time.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Cost {
    pub calls: u64,
    pub secs: f64,
}

/// Runs `spock trace`, once per question. A question's key names what it means, so two runs
/// that ask the same thing (the same state, the same input) share one answer. Each arm pays
/// for a question the first time it asks it, as it would with its own cache.
pub struct Oracle {
    spec: PathBuf,
    answers: HashMap<String, (bool, f64)>,
    paid: HashMap<&'static str, HashSet<String>>,
    pub cost: BTreeMap<&'static str, Cost>,
}

impl Oracle {
    pub fn new(spec: &Path) -> Oracle {
        Oracle {
            spec: spec.to_path_buf(),
            answers: HashMap::new(),
            paid: HashMap::new(),
            cost: BTreeMap::new(),
        }
    }

    /// What each arm spent since the last call, and forget what it paid for: the next
    /// configuration pays again, while `spock` still runs once per question.
    pub fn take_cost(&mut self) -> BTreeMap<&'static str, Cost> {
        self.paid.clear();
        std::mem::take(&mut self.cost)
    }

    pub fn matches(
        &mut self,
        arm: &'static str,
        model: &str,
        run: &Run,
        key: String,
    ) -> Result<bool, String> {
        let key = format!("{model}|{key}");
        let (answer, secs) = match self.answers.get(&key) {
            Some(known) => *known,
            None => {
                let start = Instant::now();
                let answer = check(&self.spec, model, run)? == Verdict::Pass;
                let known = (answer, start.elapsed().as_secs_f64());
                self.answers.insert(key.clone(), known);
                known
            }
        };
        if self.paid.entry(arm).or_default().insert(key) {
            let cost = self.cost.entry(arm).or_default();
            cost.calls += 1;
            cost.secs += secs;
        }
        Ok(answer)
    }
}

/// Probes every input at each point of an execution and records each arm's verdict on each
/// refusal.
pub struct Prober {
    model: String,
    visible: String,
    hidden: Vec<String>,
    hidden_inputs: Vec<Input>,
    inputs: Vec<Input>,
    footprints: &'static Footprints,
    wrong: &'static Footprints,
    pub oracle: Oracle,
    seen: HashSet<String>,
    closures: HashMap<String, Vec<(Value, Run)>>,
    pub records: Vec<Value>,
}

impl Prober {
    /// `all` is every input of every action; the model's `hidden` ones are driven only by
    /// the closure, and the rest are probed. `wrong` is a deliberately unsound table (F1),
    /// scored beside the right one.
    pub fn new(
        oracle: Oracle,
        model: &str,
        visible: &str,
        hidden: &[String],
        all: Vec<Input>,
        footprints: &'static Footprints,
        wrong: &'static Footprints,
    ) -> Prober {
        let (hidden_inputs, inputs) = all
            .into_iter()
            .partition(|i| hidden.iter().any(|h| *h == i.action));
        Prober {
            model: model.to_string(),
            visible: visible.to_string(),
            hidden: hidden.to_vec(),
            hidden_inputs,
            inputs,
            footprints,
            wrong,
            oracle,
            seen: HashSet::new(),
            closures: HashMap::new(),
            records: vec![],
        }
    }

    pub fn is_hidden(&self, input: &Input) -> bool {
        self.hidden.iter().any(|h| *h == input.action)
    }

    fn record(&mut self, ctx: &Value, kind: &str, fields: Value) {
        let mut r = ctx.clone();
        r["kind"] = json!(kind);
        r["model"] = json!(self.model);
        for (k, v) in fields.as_object().into_iter().flatten() {
            r[k] = v.clone();
        }
        self.records.push(r);
    }

    /// Whether the model enables `input` at the state `twin` ends in, asked exactly: the
    /// twin has no hidden actions and observes every field.
    fn enabled(
        &mut self,
        arm: &'static str,
        twin: &Run,
        state: &Value,
        input: &Input,
    ) -> Result<bool, String> {
        let mut asked = twin.clone();
        asked.step(input, &json!({}));
        let visible = self.visible.clone();
        self.oracle.matches(
            arm,
            &visible,
            &asked,
            format!("enabled|{state}|{}|{}", input.action, input.args),
        )
    }

    /// Today's strict trick on the model's log: hidden steps may come before the line.
    fn naive<T: Target>(
        &mut self,
        arm: &'static str,
        exec: &Execution<T>,
        input: &Input,
    ) -> Result<bool, String> {
        let mut asked = exec.log.clone();
        asked.step(input, &json!({}));
        let model = self.model.clone();
        let last = exec.last.observe()?;
        self.oracle.matches(
            arm,
            &model,
            &asked,
            format!("naive|{last}|{}|{}", input.action, input.args),
        )
    }

    /// The states hidden steps reach from the last logged line, that line's state included,
    /// each with a twin run that ends in it. Every step is checked as a twin step.
    fn closure<T: Target>(&mut self, exec: &Execution<T>) -> Result<Vec<(Value, Run)>, String> {
        let start = exec.last.observe()?;
        if let Some(known) = self.closures.get(&start.to_string()) {
            return Ok(known.clone());
        }
        let mut seen = HashSet::from([start.to_string()]);
        let mut out = vec![(start, exec.last_twin.clone())];
        let mut queue = vec![(exec.last.clone(), exec.last_twin.clone())];
        while let Some((t, twin)) = queue.pop() {
            let from = t.observe()?;
            for h in self.hidden_inputs.clone() {
                let mut u = t.clone();
                if u.apply(&h)? != Applied::Took {
                    continue;
                }
                let to = u.observe()?;
                let mut stepped = twin.clone();
                stepped.step(&h, &to);
                let visible = self.visible.clone();
                let key = format!("step|{from}|{}|{}|{to}", h.action, h.args);
                if !self.oracle.matches("a3", &visible, &stepped, key)? {
                    return Err(format!(
                        "the implementation took hidden step {} {} from {from}, which the \
                         model doesn't",
                        h.action, h.args
                    ));
                }
                if seen.insert(to.to_string()) {
                    out.push((to, stepped.clone()));
                    queue.push((u, stepped));
                }
            }
        }
        self.closures
            .insert(exec.last.observe()?.to_string(), out.clone());
        Ok(out)
    }

    /// Tries every input on a clone of the execution's target, and records each arm's
    /// verdict on each refusal not seen before. `ctx` labels the records.
    pub fn probe<T: Target>(&mut self, exec: &Execution<T>, ctx: &Value) -> Result<(), String> {
        let current = exec.target.observe()?;
        let last = exec.last.observe()?;
        for input in self.inputs.clone() {
            // Every arm's verdict depends only on these.
            let key = format!("{last}|{current}|{}|{}", input.action, input.args);
            if !self.seen.insert(key.clone()) {
                continue;
            }
            let mut t = exec.target.clone();
            let applied = t.apply(&input)?;
            if let Applied::Unsupported(_) = applied {
                continue;
            }
            if applied == Applied::Took {
                let after = t.observe()?;
                let mut twin = exec.twin.clone();
                twin.step(&input, &after);
                let visible = self.visible.clone();
                let q = format!("taken|{current}|{}|{}|{after}", input.action, input.args);
                if !self.oracle.matches("taken", &visible, &twin, q)? {
                    self.record(
                        ctx,
                        "taken, model refuses",
                        json!({ "input": input_json(&input) }),
                    );
                }
                continue;
            }
            if t.observe()? != current {
                self.record(
                    ctx,
                    "refusal with effect",
                    json!({ "input": input_json(&input) }),
                );
                continue;
            }
            let a0 = Answer::fail_if(self.enabled("a0", &exec.twin, &current, &input)?);
            let naive = self.naive("a1", exec, &input)?;
            let a1 = Answer::fail_if(naive);
            let a2d = Answer::fail_if(self.enabled("a2d", &exec.last_twin, &last, &input)?);
            let closure = self.closure(exec)?;
            let mut enabled = 0;
            for (state, twin) in &closure {
                enabled += usize::from(self.enabled("a3", twin, state, &input)?);
            }
            let a3 = Answer::must(enabled, closure.len());
            let exact = self.footprints.exact(&input.action, &self.hidden);
            let a4 = if exact {
                Answer::fail_if(self.naive("a4", exec, &input)?)
            } else {
                Answer::Inconclusive
            };
            let f1_exact = self.wrong.exact(&input.action, &self.hidden);
            let a4_f1 = if f1_exact {
                Answer::fail_if(self.naive("a4_f1", exec, &input)?)
            } else {
                Answer::Inconclusive
            };
            self.record(
                ctx,
                "refusal",
                json!({
                    "key": key,
                    "point": exec.point(),
                    "logged": exec.log.steps(),
                    "since": exec.since.iter().map(input_json).collect::<Vec<_>>(),
                    "input": input_json(&input),
                    "a0": a0, "a1": a1, "a2": a1, "a2d": a2d, "a3": a3, "a4": a4,
                    "a4_f1": a4_f1, "a5": Answer::Pass,
                    "a4_exact": exact, "a4_f1_exact": f1_exact,
                    "closure": closure.len(), "closure_enabled": enabled,
                    // A1 asks "enabled after some hidden steps": the closure's "some".
                    "a1_agrees_with_closure": naive == (enabled > 0),
                }),
            );
        }
        Ok(())
    }

    /// Checks both logs of a finished execution: the model's against the model, and the
    /// twin against the twin model.
    pub fn finish<T: Target>(&mut self, exec: &Execution<T>, ctx: &Value) -> Result<(), String> {
        let (model, visible) = (self.model.clone(), self.visible.clone());
        let log = self
            .oracle
            .matches("replay", &model, &exec.log, exec.log.jsonl())?;
        let twin = self
            .oracle
            .matches("replay", &visible, &exec.twin, exec.twin.jsonl())?;
        if !log || !twin {
            self.record(ctx, "log mismatch", json!({ "log": log, "twin": twin }));
        }
        Ok(())
    }

    /// A witness step the implementation refused: plain replay catches that.
    pub fn refused_step(&mut self, ctx: &Value, input: &Input, why: &str) {
        self.record(
            ctx,
            "witness step refused",
            json!({ "input": input_json(input), "why": why }),
        );
    }
}

fn input_json(i: &Input) -> Value {
    json!({ "action": i.action, "args": i.args })
}
