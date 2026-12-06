//! The driver contract as the replay loop reads it: a refusal is a verdict on the system, an
//! unsupported input skips and counts, and a driver error aborts the run. Needs `spock` on the
//! PATH or `$SPOCK_BIN` for the tests that reach `spock trace`.

use std::collections::HashSet;
use std::path::PathBuf;

use harness::{Applied, DriverError, Input, Kind, RunError, Target, Verdict, Witness};
use serde_json::{Value, json};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/counter.spock")
}

/// What the counter does with `inc` at each count.
#[derive(Clone, Copy)]
enum Answer {
    /// Count up, and show it.
    Take,
    /// Count up, and show `n + 2`: a wrong effect.
    TakeWrong,
    Refuse,
    Unsupported,
    Fail,
}

#[derive(Clone)]
struct Counter {
    n: i64,
    shown: i64,
    /// The answer at each count: index `n`.
    answers: [Answer; 3],
    observe_fails: bool,
}

impl Counter {
    fn new(answers: [Answer; 3]) -> Counter {
        Counter {
            n: 0,
            shown: 0,
            answers,
            observe_fails: false,
        }
    }
}

impl Target for Counter {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        assert_eq!(input.action, "State::inc");
        Ok(match self.answers[self.n as usize] {
            Answer::Take => {
                self.n += 1;
                self.shown = self.n;
                Applied::Took
            }
            Answer::TakeWrong => {
                self.n += 1;
                self.shown = self.n + 2;
                Applied::Took
            }
            Answer::Refuse => Applied::Refused(format!("no inc at {}", self.n)),
            Answer::Unsupported => Applied::Unsupported("the counter can't count".into()),
            Answer::Fail => return Err(DriverError("the counter's server is down".into())),
        })
    }

    fn observe(&self) -> Result<Value, DriverError> {
        if self.observe_fails {
            return Err(DriverError("can't read the counter".into()));
        }
        Ok(json!({ "n": self.shown }))
    }
}

fn inc() -> Input {
    Input {
        action: "State::inc".into(),
        args: json!([]),
    }
}

fn witness(steps: usize, probe: bool) -> Witness {
    Witness {
        action: "test".into(),
        inputs: vec![inc(); steps],
        probe: probe.then(inc),
    }
}

fn replay(
    target: Counter,
    w: &Witness,
    probes: &[Input],
    strict: bool,
) -> Result<Verdict, RunError> {
    harness::replay(
        &spec(),
        "demo",
        target,
        w,
        probes,
        strict,
        &mut HashSet::new(),
    )
}

#[test]
fn a_driver_error_aborts_the_run() {
    let target = Counter::new([Answer::Take, Answer::Fail, Answer::Take]);
    match replay(target, &witness(2, false), &[], false) {
        Err(RunError::Driver(DriverError(why))) => assert_eq!(why, "the counter's server is down"),
        other => panic!("a driver error must abort the run: {other:?}"),
    }
}

#[test]
fn a_driver_error_in_a_probe_aborts_the_run() {
    let target = Counter::new([Answer::Take, Answer::Fail, Answer::Take]);
    match replay(target, &witness(1, false), &[inc()], false) {
        Err(RunError::Driver(_)) => {}
        other => panic!("a driver error must abort the run: {other:?}"),
    }
}

#[test]
fn an_observation_that_fails_aborts_the_run() {
    let mut target = Counter::new([Answer::Take; 3]);
    target.observe_fails = true;
    assert!(matches!(
        replay(target, &witness(1, false), &[], false),
        Err(RunError::Driver(_))
    ));
}

#[test]
fn an_unsupported_step_skips_the_witness_and_counts() {
    let before = harness::unsupported();
    let target = Counter::new([Answer::Take, Answer::Unsupported, Answer::Take]);
    let verdict = replay(target, &witness(2, false), &[], false).unwrap();
    assert_eq!(
        verdict,
        Verdict::Unsupported {
            at: 1,
            input: inc(),
            reason: "the counter can't count".into()
        }
    );
    assert!(harness::unsupported() > before);
}

#[test]
fn an_unsupported_probe_is_skipped_and_counted() {
    let before = harness::unsupported();
    let target = Counter::new([Answer::Take, Answer::Unsupported, Answer::Take]);
    let verdict = replay(target, &witness(1, false), &[inc()], true).unwrap();
    assert_eq!(verdict, Verdict::Pass);
    assert!(harness::unsupported() > before);
}

#[test]
fn a_refused_step_fails_as_refused_enabled() {
    let target = Counter::new([Answer::Take, Answer::Refuse, Answer::Take]);
    let Verdict::Fail(f) = replay(target, &witness(2, false), &[], false).unwrap() else {
        panic!("a refused witness step fails");
    };
    assert_eq!((f.kind, f.at, f.probe), (Kind::RefusedEnabled, 1, false));
}

#[test]
fn strict_fails_a_refusal_whose_step_breaks_an_invariant() {
    // At 1 the model takes `inc` to 2, which breaks `small`. The step exists, so the model
    // enables the input, and the implementation refusing it is a failure.
    let target = Counter::new([Answer::Take, Answer::Refuse, Answer::Refuse]);
    let Verdict::Fail(f) = replay(target, &witness(1, true), &[], true).unwrap() else {
        panic!(
            "refusing an enabled input fails strict mode, even where the step breaks an invariant"
        );
    };
    assert_eq!((f.kind, f.at, f.probe), (Kind::RefusedEnabled, 1, true));
}

#[test]
fn strict_passes_a_refusal_the_model_shares() {
    // At 2 the model refuses `inc` too.
    let target = Counter::new([Answer::Take, Answer::Take, Answer::Refuse]);
    let w = Witness {
        action: "test".into(),
        inputs: vec![inc(); 2],
        probe: Some(inc()),
    };
    // The run itself breaks `small` at 2, so the verdict is that, not the probe's.
    let Verdict::Fail(f) = replay(target, &w, &[], true).unwrap() else {
        panic!("the run breaks small");
    };
    assert_eq!(f.kind, Kind::Violated("State::small".into()));
}

#[test]
fn strict_blames_a_diverged_prefix_not_the_probe() {
    // The first step shows the wrong count, and the implementation then refuses `inc`.
    let target = Counter::new([Answer::TakeWrong, Answer::Refuse, Answer::Refuse]);
    let Verdict::Fail(f) = replay(target, &witness(1, true), &[], true).unwrap() else {
        panic!("a diverged run fails");
    };
    assert_eq!((f.kind, f.at, f.probe), (Kind::Diverged, 0, false));
}
