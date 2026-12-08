//! How a replay asks `spock` about its run: one `spock trace --session` per thread, model and
//! binary, kept open across runs, or a `spock trace` process per question where the binary
//! has no sessions or `SPOCK_SESSION=0`.
//!
//! Both give the same answers. A session is told the run's lines only when a question needs
//! them, as a process per question checks the run only then: a run that has gone wrong is
//! found at the same question either way.
//!
//! A state's probes are asked together where the session takes `peeks` and `enableds`: one
//! request for the taken ones and one for the refused, each answer the one a request per probe
//! gives. A session without them, or `HARNESS_BATCH=0`, is asked a probe at a time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

use crate::{Input, Run, TRACE_CALLS, Traced, spock, trace, traced};

/// What a refused input's question found.
pub(crate) enum Refused {
    /// The model enables the input where the run is.
    Enabled,
    /// The model refuses it too.
    Disabled,
    /// The run before the input already fails, at a line before it.
    Before(Traced),
}

/// Asks `spock` about one replay's run.
pub(crate) struct Checker<'a> {
    spec: &'a Path,
    model: &'a str,
    session: Option<Session>,
    /// The run's lines the session has taken.
    pushed: usize,
}

impl<'a> Checker<'a> {
    /// A checker for a new run, on this thread's session for `spec` and `model` if there can
    /// be one.
    pub(crate) fn new(spec: &'a Path, model: &'a str) -> Result<Checker<'a>, String> {
        let session = Session::take(spec, model)?;
        Ok(Checker {
            spec,
            model,
            session,
            pushed: 0,
        })
    }

    /// `run` plus the line `input` took to `observed`: [`trace`]'s answer for it.
    pub(crate) fn taken(
        &mut self,
        run: &Run,
        input: &Input,
        observed: &Value,
    ) -> Result<Traced, String> {
        if self.session.is_none() {
            let mut probed = run.clone();
            probed.step(input, observed);
            return trace(self.spec, self.model, &probed);
        }
        if let Some(failed) = self.sync(run)? {
            return Ok(failed);
        }
        // Written straight from `observed`: no copy of the state is built per probe.
        #[derive(serde::Serialize)]
        struct Line<'l> {
            action: &'l str,
            args: &'l Value,
            state: &'l Value,
        }
        let line = Line {
            action: &input.action,
            args: &input.args,
            state: observed,
        };
        let line = serde_json::to_string(&line).map_err(|e| e.to_string())?;
        self.ask_text(format!("{{\"peek\":{line}}}"))
    }

    /// Whether the model enables `input`, which the system refused, after `run`.
    pub(crate) fn refused(&mut self, run: &Run, input: &Input) -> Result<Refused, String> {
        let Some(_) = &self.session else {
            // A line with the action and arguments and no state asks just that, as `spock
            // trace` reads a field left out as unknown.
            let mut asked = run.clone();
            asked.step(input, &json!({}));
            let traced = trace(self.spec, self.model, &asked)?;
            return Ok(match traced.line() {
                Some(line) if line < asked.len() => Refused::Before(traced),
                Some(_) if matches!(traced, Traced::Diverges { .. }) => Refused::Disabled,
                // A step matches: the model enables the input, even where that step then
                // breaks an invariant.
                _ => Refused::Enabled,
            });
        };
        if let Some(failed) = self.sync(run)? {
            return Ok(Refused::Before(failed));
        }
        let request = json!({"enabled": {"action": input.action, "args": input.args}});
        TRACE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let answer = self.session().ask(&request)?;
        enabled(&answer)
    }

    /// The run's failure, where a line of `run` the session hasn't taken yet is refused: what
    /// any question after `run` would answer first.
    pub(crate) fn before(&mut self, run: &Run) -> Result<Option<Traced>, String> {
        match self.session {
            Some(_) => self.sync(run),
            None => Ok(None),
        }
    }

    /// [`Checker::taken`] of each probe, tried from the same state after `run`: one request
    /// where the session takes `peeks`. Asked after [`Checker::before`] found nothing.
    pub(crate) fn takens(
        &mut self,
        run: &Run,
        probes: &[(&Input, &Value)],
    ) -> Result<Vec<Traced>, String> {
        if probes.len() < 2 || !self.batches() {
            return probes.iter().map(|(i, o)| self.taken(run, i, o)).collect();
        }
        if let Some(failed) = self.sync(run)? {
            return Ok(vec![failed; probes.len()]);
        }
        #[derive(serde::Serialize)]
        struct Line<'l> {
            action: &'l str,
            args: &'l Value,
            state: &'l Value,
        }
        let lines: Vec<Line> = probes
            .iter()
            .map(|(input, observed)| Line {
                action: &input.action,
                args: &input.args,
                state: observed,
            })
            .collect();
        let lines = serde_json::to_string(&lines).map_err(|e| e.to_string())?;
        let Some(answers) = self.ask_many(format!("{{\"peeks\":{lines}}}"), probes.len())? else {
            return probes.iter().map(|(i, o)| self.taken(run, i, o)).collect();
        };
        answers
            .iter()
            .map(|answer| match answer["outcome"]["kind"].as_str() {
                Some("took") => Ok(Traced::Matches { most: 0 }),
                _ => traced(answer),
            })
            .collect()
    }

    /// [`Checker::refused`] of each input, refused from the same state after `run`: one
    /// request where the session takes `enableds`. Asked after [`Checker::before`] found
    /// nothing.
    pub(crate) fn refuseds(
        &mut self,
        run: &Run,
        inputs: &[&Input],
    ) -> Result<Vec<Refused>, String> {
        if inputs.len() < 2 || !self.batches() {
            return inputs.iter().map(|i| self.refused(run, i)).collect();
        }
        if let Some(failed) = self.sync(run)? {
            return Ok(inputs
                .iter()
                .map(|_| Refused::Before(failed.clone()))
                .collect());
        }
        let lines: Vec<Value> = inputs
            .iter()
            .map(|i| json!({"action": i.action, "args": i.args}))
            .collect();
        let request = json!({ "enableds": lines }).to_string();
        let Some(answers) = self.ask_many(request, inputs.len())? else {
            return inputs.iter().map(|i| self.refused(run, i)).collect();
        };
        answers.iter().map(enabled).collect()
    }

    /// Whether the session can take a list of questions in one request.
    fn batches(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.batches)
    }

    /// The answers to a `peeks` or `enableds` request of `n` questions, each counted as a
    /// call; `None` where the session has no such request, which it then isn't asked again.
    fn ask_many(&mut self, request: String, n: usize) -> Result<Option<Vec<Value>>, String> {
        let mut answer = self.session().ask_text(request)?;
        if answer["outcome"]["kind"] != "answers" {
            if answer["outcome"]["kind"] == "error" {
                self.session().batches = false;
                return Ok(None);
            }
            return Err(format!("spock trace --session: {answer}"));
        }
        TRACE_CALLS.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        match answer["answers"].take() {
            Value::Array(answers) if answers.len() == n => Ok(Some(answers)),
            answers => Err(format!(
                "spock trace --session: {n} answers asked, got {answers}"
            )),
        }
    }

    /// [`trace`]'s answer for the whole run.
    pub(crate) fn whole(&mut self, run: &Run) -> Result<Traced, String> {
        if self.session.is_none() {
            return trace(self.spec, self.model, run);
        }
        if let Some(failed) = self.sync(run)? {
            return Ok(failed);
        }
        self.ask(json!({"finish": true}))
    }

    /// Pushes the lines of `run` the session hasn't taken: a failure if one is refused.
    fn sync(&mut self, run: &Run) -> Result<Option<Traced>, String> {
        while self.pushed < run.lines.len() {
            let line = &run.lines[self.pushed];
            let answer = self.session().ask(&json!({ "push": line }))?;
            if answer["outcome"]["kind"] != "took" {
                // A refused line ends the run's questions: each later one would be refused.
                TRACE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return traced(&answer).map(Some);
            }
            self.pushed += 1;
        }
        Ok(None)
    }

    /// A question whose answer is a trace report, counted as one `spock trace` call.
    fn ask(&mut self, request: Value) -> Result<Traced, String> {
        self.ask_text(request.to_string())
    }

    /// [`Checker::ask`], of a request already written.
    fn ask_text(&mut self, request: String) -> Result<Traced, String> {
        TRACE_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let answer = self.session().ask_text(request)?;
        match answer["outcome"]["kind"].as_str() {
            Some("took") => Ok(Traced::Matches { most: 0 }),
            _ => traced(&answer),
        }
    }

    fn session(&mut self) -> &mut Session {
        self.session.as_mut().expect("a session")
    }
}

/// What an `enabled` answer says of a refused input.
fn enabled(answer: &Value) -> Result<Refused, String> {
    let outcome = &answer["outcome"];
    match (outcome["kind"].as_str(), outcome["holds"].as_str()) {
        (Some("enabled"), Some("none")) => Ok(Refused::Disabled),
        // In a fully observed run the run is in one state; in some of several is enabled, as
        // a match of the line was.
        (Some("enabled"), Some(_)) => Ok(Refused::Enabled),
        _ => Err(format!("spock trace --session: {answer}")),
    }
}

impl Drop for Checker<'_> {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            session.keep(self.spec, self.model);
        }
    }
}

/// Which sessions a thread keeps: by binary, spec and model.
type Key = (PathBuf, PathBuf, String);

thread_local! {
    /// This thread's sessions, each `None` where the binary has none.
    static SESSIONS: RefCell<HashMap<Key, Option<Session>>> = RefCell::new(HashMap::new());
    /// Whether this thread's replays use sessions, where [`use_sessions`] said.
    static USE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether this thread's replays ask a session (where the binary has them) or a `spock
/// trace` process per question, over `SPOCK_SESSION`: for tests that compare the two.
pub fn use_sessions(on: bool) {
    USE.with(|u| u.set(Some(on)));
}

/// A `spock trace --session` process.
struct Session {
    child: Child,
    /// None once dropped, which ends the process.
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    /// Whether it takes `peeks` and `enableds`, until a request of them is an error.
    batches: bool,
}

impl Session {
    /// This thread's session for `spec` and `model`, reset for a new run; a new one if it has
    /// none; or none where the binary can't keep one or `SPOCK_SESSION=0`.
    fn take(spec: &Path, model: &str) -> Result<Option<Session>, String> {
        let off = std::env::var_os("SPOCK_SESSION").is_some_and(|v| v == "0");
        if !USE.with(|u| u.get()).unwrap_or(!off) {
            return Ok(None);
        }
        let key = (spock(), spec.to_path_buf(), model.to_string());
        let kept = SESSIONS.with(|s| s.borrow_mut().remove(&key));
        match kept {
            // The binary has no sessions: remember that.
            Some(None) => {
                SESSIONS.with(|s| s.borrow_mut().insert(key, None));
                Ok(None)
            }
            Some(Some(mut session)) => match session.reset() {
                Ok(()) => Ok(Some(session)),
                Err(_) => Session::open(spec, model).map(Some),
            },
            None => match Session::open(spec, model) {
                Ok(session) => Ok(Some(session)),
                Err(_) if !Session::supported() => {
                    SESSIONS.with(|s| s.borrow_mut().insert(key, None));
                    Ok(None)
                }
                Err(e) => Err(e),
            },
        }
    }

    /// Gives the session back to this thread for its next run.
    fn keep(self, spec: &Path, model: &str) {
        let key = (spock(), spec.to_path_buf(), model.to_string());
        SESSIONS.with(|s| s.borrow_mut().insert(key, Some(self)));
    }

    /// Whether `spock trace` takes `--session`.
    fn supported() -> bool {
        Command::new(spock())
            .args(["trace", "--help"])
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("--session"))
    }

    fn open(spec: &Path, model: &str) -> Result<Session, String> {
        let mut child = Command::new(spock())
            .args([
                "trace",
                "--session",
                "--require-all-fields",
                "--model",
                model,
            ])
            .arg(spec)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("running {}: {e}", spock().display()))?;
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        let mut session = Session {
            child,
            stdin,
            stdout,
            batches: std::env::var_os("HARNESS_BATCH").is_none_or(|v| v != "0"),
        };
        session.reset()?;
        Ok(session)
    }

    fn reset(&mut self) -> Result<(), String> {
        let answer = self.ask(&json!({"reset": true}))?;
        match answer["outcome"]["kind"].as_str() {
            Some("reset") => Ok(()),
            _ => Err(format!("spock trace --session: {answer}")),
        }
    }

    /// The answer to one request.
    fn ask(&mut self, request: &Value) -> Result<Value, String> {
        self.ask_text(request.to_string())
    }

    /// [`Session::ask`], of a request already written, without its newline.
    fn ask_text(&mut self, mut request: String) -> Result<Value, String> {
        let gone = |e: std::io::Error| format!("spock trace --session: {e}");
        // One write: the pipe is unbuffered, and the session wakes for each.
        let stdin = self.stdin.as_mut().expect("an open session");
        request.push('\n');
        stdin.write_all(request.as_bytes()).map_err(gone)?;
        let mut line = String::new();
        if self.stdout.read_line(&mut line).map_err(gone)? == 0 {
            return Err("spock trace --session exited".into());
        }
        serde_json::from_str(&line).map_err(|e| format!("spock trace --session: {e}: {line}"))
    }
}

impl Drop for Session {
    /// Closes the session's stdin, which ends it, and waits for it.
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.wait();
    }
}
