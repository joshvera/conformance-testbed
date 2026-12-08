//! The relay's pre-registered measurement (`eval/quiescence/PREREG.md`, items 1, 2 and 6): the
//! clean relay over 1,000 runs, and every mechanical mutant of `consensus::relay_m` in arm W
//! with the client's fields logged, W with the inbox logged too, and W0. Ignored: run with
//! `cargo test -p relay-driver --release --test measure -- --ignored --nocapture`; each line
//! goes to stdout and to `$MEASURE_OUT`.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use consensus::{mutant, relay, relay_m};
use harness::quiet::{Counts, NoCertificate, counts, record};
use harness::{Input, Verdict, Witness};
use relay_driver::{Link, Log, REQS, Rig};
use serde_json::{Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn spec() -> PathBuf {
    root().join("specs/relay/relay.spock")
}

#[derive(Clone, Copy, Debug)]
enum Arm {
    /// Waits, client's fields logged.
    W,
    /// Waits, the server's inbox logged too.
    WInbox,
    /// Waits, never certifies idleness.
    W0,
}

/// One run: what it is, the model, the visible witness, the link's seed, and the probes.
struct Case {
    what: String,
    model: &'static str,
    w: Witness,
    seed: u64,
    requests: usize,
}

/// Action witnesses of the small model × `seeds` link seeds, then `walks` walks of 30 steps on
/// the wide model, hidden steps left to the system.
fn cases(seeds: u64, walks: u64) -> Vec<Case> {
    let cover = harness::cover(&spec(), "small").expect("spock check --cover actions");
    let hidden = cover.hidden.clone().expect("spock reports hidden actions");
    let mut all = vec![];
    for seed in 0..seeds {
        for w in &cover.witnesses {
            let w = relay_driver::visible(w.clone(), &hidden);
            all.push(Case {
                what: format!("{} seed {seed}", w.action),
                model: "small",
                w,
                seed,
                requests: 2,
            });
        }
    }
    for seed in 0..walks {
        let (inputs, _) = harness::shrink::walk(&spec(), "wide", seed, 30).expect("spock walk");
        let walk = Witness { action: format!("walk {seed}"), inputs, probe: None };
        let w = relay_driver::visible(walk, &hidden);
        all.push(Case { what: format!("walk {seed}"), model: "wide", w, seed, requests: 3 });
    }
    all
}

fn probes(requests: usize) -> Vec<Input> {
    REQS[..requests]
        .iter()
        .map(|r| Input { action: "Relay::send".into(), args: json!([r]) })
        .collect()
}

fn replay<L: Link>(arm: Arm, link: L, case: &Case) -> Verdict {
    let (spec, probes, mut seen) = (spec(), probes(case.requests), HashSet::new());
    let verdict = match arm {
        Arm::W => harness::replay(
            &spec,
            case.model,
            Rig::new(link, Log::Client, case.requests),
            &case.w,
            &probes,
            false,
            &mut seen,
        ),
        Arm::WInbox => harness::replay(
            &spec,
            case.model,
            Rig::new(link, Log::Inbox, case.requests),
            &case.w,
            &probes,
            false,
            &mut seen,
        ),
        Arm::W0 => {
            let rig = NoCertificate(Rig::new(link, Log::Client, case.requests));
            harness::replay(&spec, case.model, rig, &case.w, &probes, false, &mut seen)
        }
    };
    verdict.unwrap_or_else(|e| panic!("{arm:?} {}: {e}", case.what))
}

fn kind(v: &Verdict) -> Value {
    match v {
        Verdict::Fail(f) => serde_json::to_value(&f.kind).unwrap(),
        other => json!(other.to_string()),
    }
}

/// What the waits did between `before` and now.
fn waits(before: &Counts) -> Value {
    let after = counts();
    json!({
        "waits": after.waits - before.waits,
        "idle": after.idle - before.idle,
        "several": after.several - before.several,
        "settled": after.settled - before.settled,
        "quiescent": after.quiescent - before.quiescent,
        "quiescent_several": after.quiescent_several - before.quiescent_several,
        "inconclusive": after.inconclusive - before.inconclusive,
        "busy": after.busy - before.busy,
    })
}

/// Item 1, bars 1–3: the clean relay over at least 1,000 runs, client's fields logged.
#[test]
#[ignore = "the pre-registered clean check; run by hand"]
fn clean_thousand() {
    let cases = cases(100, 500);
    let before = counts();
    let failed: Vec<String> = cases
        .iter()
        .filter_map(|case| match replay(Arm::W, relay::Relay::new(case.seed), case) {
            v @ Verdict::Fail(_) => Some(format!("{}: {v}", case.what)),
            _ => None,
        })
        .collect();
    record(&json!({
        "module": "relay",
        "subject": "clean",
        "arm": "W",
        "check": "thousand",
        "spock": harness::spock_commit(),
        "runs": cases.len(),
        "failed": failed,
        "counts": waits(&before),
    }));
}

/// Items 1 (bars 4–5), 2 and 6: every mechanical mutant in each arm, with its reach.
#[test]
#[ignore = "the pre-registered mechanical-mutant measurement; run by hand"]
fn mechanical() {
    std::panic::set_hook(Box::new(|_| {}));
    let cases = cases(20, 20);
    let labels = harness::quiet::labels(&root().join("eval/quiescence/labels-relay.json"));
    for (id, label) in labels {
        for arm in [Arm::W, Arm::WInbox, Arm::W0] {
            let before = counts();
            let (mut reached, mut kills, mut quiescent, mut unreached_kills) = (0, 0, 0, 0);
            let mut panicked = 0;
            let mut first: Vec<Value> = vec![];
            // Each run's outcome, in order: a behaviour is the same outcome in every run.
            let mut outcomes: Vec<Value> = vec![];
            for case in &cases {
                mutant::set(Some(id));
                // A crash mutant panics inside the system: a run that panics is counted, not
                // a verdict.
                let v = catch_unwind(AssertUnwindSafe(|| {
                    replay(arm, relay_m::Relay::new(case.seed), case)
                }));
                let reach = mutant::reached();
                mutant::set(None);
                reached += usize::from(reach);
                let Ok(v) = v else {
                    panicked += 1;
                    outcomes.push(json!("panicked"));
                    continue;
                };
                outcomes.push(match &v {
                    Verdict::Fail(_) => kind(&v),
                    other => json!(other.to_string()),
                });
                if let Verdict::Fail(_) = &v {
                    kills += 1;
                    quiescent += usize::from(kind(&v) == "quiescent");
                    unreached_kills += usize::from(!reach);
                    if first.len() < 3 {
                        first.push(json!({"run": case.what, "kind": kind(&v)}));
                    }
                }
            }
            record(&json!({
                "module": "relay",
                "mutant": id,
                "label": label,
                "arm": format!("{arm:?}"),
                "spock": harness::spock_commit(),
                "runs": cases.len(),
                "reached": reached,
                "failed_runs": kills,
                "quiescent_runs": quiescent,
                "kills_unreached": unreached_kills,
                "panicked_runs": panicked,
                "outcomes": outcomes,
                "first_kills": first,
                "counts": waits(&before),
            }));
        }
    }
}
