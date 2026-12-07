//! Replays behaviors the checker generates against both stores and checks what they
//! observed with `spock trace`. Needs `spock` on the PATH or `$SPOCK_BIN`.

mod common;

use std::collections::HashSet;

use common::{MODEL, probes, spec, start};
use consensus::hints::Store as MainStore;
use consensus::hints_control::Store as ControlStore;
use consensus::hints_v3::Store as V3Store;
use harness::{Input, Verdict, Witness};
use hints_driver::Store;
use hints_driver::generated::State;

fn run<S: Store>(
    witnesses: &[Witness],
    init: &State,
    probes: &[Input],
    strict: bool,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut failed = vec![];
    for w in witnesses {
        let verdict = harness::replay(
            &spec(),
            MODEL,
            start::<S>(init),
            w,
            probes,
            strict,
            &mut seen,
        )
        .expect("spock");
        eprintln!("{:<26} {} steps  {verdict}", w.action, w.inputs.len());
        if let Verdict::Fail(failure) = &verdict {
            eprintln!("  signature: {}", failure.signature());
            failed.push(w.action.clone());
        }
    }
    failed
}

fn init() -> (State, Vec<Witness>) {
    let cover = harness::cover(&spec(), MODEL).expect("spock check --cover actions");
    let init: State = serde_json::from_value(cover.init.clone()).expect("an initial state");
    (init, cover.witnesses)
}

fn conforms<S: Store>() {
    let (init, mut witnesses) = init();
    assert_eq!(witnesses.len(), 7);
    let failed = run::<S>(&witnesses, &init, &[], false);
    assert!(failed.is_empty(), "actions failed: {failed:?}");
    witnesses.extend(harness::guards(&spec(), MODEL).expect("spock check --cover guards"));
    let failed = run::<S>(&witnesses, &init, &probes(), true);
    assert!(failed.is_empty(), "guards failed: {failed:?}");
}

/// Action witnesses, then guard witnesses strictly with every input probed after every step.
#[test]
fn main_conforms() {
    conforms::<MainStore>();
}

#[test]
fn control_conforms() {
    conforms::<ControlStore>();
}

#[test]
fn v3_conforms() {
    conforms::<V3Store>();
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
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        include_str!("../src/generated.rs"),
        "regenerate src/generated.rs"
    );
}
