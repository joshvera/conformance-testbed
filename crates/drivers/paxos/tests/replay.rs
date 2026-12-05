//! Replays the checker's shortest behavior for each action against the implementation and
//! checks what it observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.

use std::path::PathBuf;

use harness::{Run, Verdict};
use paxos_driver::Paxos;
use paxos_driver::generated::{Action, Driver, State, dispatch};

const MODEL: &str = "three_acceptors";

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/paxos/paxos.spock")
}

/// Drives one witness: a refused step fails it, and so does a run the model can't match.
fn replay(init: &State, witness: &harness::Witness) -> Verdict {
    let mut driver = match Paxos::init(init) {
        Ok(d) => d,
        Err(e) => return Verdict::Fail(e),
    };
    let mut run = Run::new(&driver.observe());
    for input in &witness.inputs {
        let action = Action::from_step(&input.action, &input.args).expect("a step of the model");
        if let Err(e) = dispatch(&mut driver, &action) {
            return Verdict::Fail(format!("{} {}: {e}", input.action, input.args));
        }
        run.step(input, &driver.observe());
    }
    harness::check(&spec(), MODEL, &run).expect("spock trace")
}

#[test]
fn every_action_witness_conforms() {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    assert!(
        cover.unreachable.is_empty(),
        "unreachable: {:?}",
        cover.unreachable
    );
    assert_eq!(cover.witnesses.len(), 4);
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    let mut failed = vec![];
    for w in &cover.witnesses {
        let verdict = replay(&init, w);
        eprintln!("{:<16} {} steps  {verdict}", w.action, w.inputs.len());
        if verdict != Verdict::Pass {
            failed.push(w.action.clone());
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn generated_code_is_current() {
    let out = std::process::Command::new(harness::spock())
        .args(["types", "--lang", "rust", "--model", MODEL])
        .arg(spec())
        .output()
        .expect("run spock types");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let checked_in = include_str!("../src/generated.rs");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        checked_in,
        "regenerate src/generated.rs"
    );
}
