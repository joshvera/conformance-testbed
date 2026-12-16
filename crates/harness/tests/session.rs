//! A replay gives the same verdict whether it asks one `spock trace --session` or a `spock
//! trace` process per question. Needs `spock` on the PATH or `$SPOCK_BIN`.

use std::path::PathBuf;

use harness::{Applied, DriverError, Input, Target, Verdict, Witness};
use serde_json::{Value, json};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/specs/counter.spock")
}

/// How a counter that should count up to 4 goes wrong.
#[derive(Clone, Copy, Debug)]
enum Bug {
    None,
    /// Its first `inc` adds 2.
    FirstIncTwice,
    /// It counts past 4.
    NoLimit,
    /// It refuses to count past 2.
    StopsAtTwo,
    /// It refuses at 4, as it should, but resets to 0.
    RefusalResets,
}

#[derive(Clone)]
struct Counter {
    bug: Bug,
    x: i64,
    incs: u32,
}

impl Target for Counter {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        assert_eq!(input.action, "State::inc");
        let limit = match self.bug {
            Bug::NoLimit => i64::MAX,
            Bug::StopsAtTwo => 2,
            _ => 4,
        };
        if self.x >= limit {
            if let Bug::RefusalResets = self.bug {
                self.x = 0;
            }
            return Ok(Applied::Refused("full".into()));
        }
        self.incs += 1;
        self.x += match self.bug {
            Bug::FirstIncTwice if self.incs == 1 => 2,
            _ => 1,
        };
        Ok(Applied::Took)
    }

    fn observe(&self) -> Result<Value, DriverError> {
        Ok(json!({"x": self.x}))
    }
}

fn inc() -> Input {
    Input {
        action: "State::inc".into(),
        args: json!([]),
    }
}

fn verdict(bug: Bug, steps: usize, strict: bool, probe_at: usize, sessions: bool) -> Verdict {
    harness::use_sessions(sessions);
    let witness = Witness {
        action: format!("{steps} incs"),
        inputs: vec![inc(); steps],
        probe: Some(inc()),
    };
    let target = Counter { bug, x: 0, incs: 0 };
    let probe_every = move |k: usize| probe_at == 0 || k == probe_at;
    harness::replay_probing(
        &spec(),
        "m",
        target,
        &witness,
        &[inc()],
        strict,
        &mut Default::default(),
        &probe_every,
    )
    .expect("spock")
}

#[test]
fn a_session_and_a_process_per_question_give_the_same_verdicts() {
    let bugs = [
        Bug::None,
        Bug::FirstIncTwice,
        Bug::NoLimit,
        Bug::StopsAtTwo,
        Bug::RefusalResets,
    ];
    let mut failures = 0;
    for bug in bugs {
        for steps in [0, 1, 3, 4] {
            for strict in [false, true] {
                for probe_at in [0, 1, 3] {
                    let session = verdict(bug, steps, strict, probe_at, true);
                    let processes = verdict(bug, steps, strict, probe_at, false);
                    let case = format!("{bug:?}, {steps} steps, strict {strict}, at {probe_at}");
                    assert_eq!(session, processes, "{case}");
                    failures += matches!(session, Verdict::Fail(_)) as usize;
                }
            }
        }
    }
    // Each bug fails somewhere, and the right counter nowhere.
    assert!(failures > 40, "{failures} failures");
}

fn counter_run(xs: &[i64]) -> harness::Run {
    let mut run = harness::Run::new(&json!({"x": 0}));
    for x in xs {
        run.step(&inc(), &json!({ "x": x }));
    }
    run
}

#[test]
fn enabledness_is_strict_about_where_the_model_refuses() {
    use harness::Enabledness;
    harness::use_sessions(true);
    let ask = |xs: &[i64]| harness::enabledness(&spec(), "m", &counter_run(xs), &inc()).expect("spock");
    // The model enables inc below 4, in the one state the run could be in.
    assert!(matches!(ask(&[]), Enabledness::Enabled { candidates: 1 }));
    assert!(matches!(ask(&[1, 2, 3]), Enabledness::Enabled { candidates: 1 }));
    // At 4 it refuses, with a state to refuse in.
    assert!(matches!(ask(&[1, 2, 3, 4]), Enabledness::Disabled { candidates: 1 }));
    // A run the model cannot have taken is no answer about the input.
    assert!(matches!(ask(&[2]), Enabledness::Before(_)));
}
