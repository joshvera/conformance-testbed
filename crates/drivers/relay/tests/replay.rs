//! Replays the relay's action witnesses with the system's own steps waited for (F0009), on
//! the clean client and server, and checks the quiescence verdict on a server that never
//! answers. Needs `spock` with `owes` on the PATH or `$SPOCK_BIN`.

use std::collections::HashSet;
use std::path::PathBuf;

use consensus::relay::Relay;
use harness::{Input, Kind, Verdict, Witness};
use relay_driver::{Log, Rig};

fn spec() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../specs/relay/relay.spock")
}

fn witnesses() -> Vec<Witness> {
    let cover = harness::cover(&spec(), "small").expect("spock check --cover actions");
    let hidden = cover.hidden.expect("spock reports hidden actions");
    cover.witnesses.into_iter().map(|w| relay_driver::visible(w, &hidden)).collect()
}

fn probes() -> Vec<Input> {
    relay_driver::REQS[..2]
        .iter()
        .map(|r| Input { action: "Relay::send".into(), args: serde_json::json!([r]) })
        .collect()
}

#[test]
fn a_clean_relay_conforms_whatever_the_network_loses() {
    for seed in 0..12 {
        for log in [Log::Client, Log::Inbox] {
            for w in witnesses() {
                let mut seen = HashSet::new();
                let rig = Rig::new(Relay::new(seed), log, 2);
                let verdict = harness::replay(&spec(), "small", rig, &w, &probes(), false, &mut seen)
                    .expect("spock");
                assert_eq!(verdict, Verdict::Pass, "seed {seed} {log:?} {}: {verdict}", w.action);
            }
        }
    }
}

/// A client that never arms its timer, so a lost request is never retransmitted: idle where
/// every state the run could be in (in flight, lost, received) owes progress on it.
#[test]
fn a_client_that_never_retransmits_is_quiescent() {
    let w = witnesses().into_iter().find(|w| w.action == "Relay::send").expect("a witness");
    let arm = consensus::relay_m::MUTANTS
        .iter()
        .find(|m| m.3.contains("timers.insert(k, self.clock + TIMEOUT)"))
        .map(|m| m.0);
    let mut kinds = vec![];
    for seed in 0..10 {
        let mut seen = HashSet::new();
        consensus::mutant::set(arm);
        let rig = Rig::new(consensus::relay_m::Relay::new(seed), Log::Client, 2);
        let verdict = harness::replay(&spec(), "small", rig, &w, &probes(), false, &mut seen);
        consensus::mutant::set(None);
        if let Verdict::Fail(f) = verdict.expect("spock") {
            kinds.push(f.kind);
        }
    }
    assert!(kinds.contains(&Kind::Quiescent), "{kinds:?}");
    assert!(kinds.iter().all(|k| *k == Kind::Quiescent), "{kinds:?}");
}
