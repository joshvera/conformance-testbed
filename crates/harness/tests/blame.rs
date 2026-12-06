//! Which input a failure is blamed on. Needs `spock` on the PATH or `$SPOCK_BIN`.

use std::path::PathBuf;

use harness::{Applied, DriverError, Input, Kind, Target, Verdict, Witness};
use serde_json::{Value, json};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/specs/counter.spock")
}

/// A counter whose first `inc` adds 2.
#[derive(Clone, Default)]
struct FirstIncTwice {
    x: i64,
    incs: u32,
}

impl Target for FirstIncTwice {
    fn apply(&mut self, input: &Input) -> Result<Applied, DriverError> {
        assert_eq!(input.action, "State::inc");
        self.incs += 1;
        self.x += if self.incs == 1 { 2 } else { 1 };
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

#[test]
fn a_probe_after_a_step_that_diverged_blames_the_step() {
    let witness = Witness {
        action: "two incs".into(),
        inputs: vec![inc(), inc()],
        probe: None,
    };
    let mut seen = Default::default();
    // Probe only after the first step, which already diverged: the probe's trace fails at
    // the step's line, not its own.
    let verdict = harness::replay_probing(
        &spec(),
        "m",
        FirstIncTwice::default(),
        &witness,
        &[inc()],
        false,
        &mut seen,
        &|k| k == 1,
    )
    .expect("spock");
    let Verdict::Fail(f) = verdict else {
        panic!("the first inc adds 2: {verdict}")
    };
    assert_eq!(f.kind, Kind::Diverged, "{f:?}");
    assert!(!f.probe, "blamed the probe: {f:?}");
    assert_eq!(f.at, 0, "{f:?}");
    assert_eq!(f.trigger, inc());
}

#[test]
fn a_probe_that_diverges_itself_is_blamed() {
    // No step before it: the probe in the initial state shows the bug.
    let witness = Witness {
        action: "no steps".into(),
        inputs: vec![],
        probe: None,
    };
    let mut seen = Default::default();
    let verdict = harness::replay(
        &spec(),
        "m",
        FirstIncTwice::default(),
        &witness,
        &[inc()],
        false,
        &mut seen,
    )
    .expect("spock");
    let Verdict::Fail(f) = verdict else {
        panic!("the first inc adds 2: {verdict}")
    };
    assert!(f.probe, "{f:?}");
    assert_eq!(f.kind, Kind::WrongEffect, "{f:?}");
}
