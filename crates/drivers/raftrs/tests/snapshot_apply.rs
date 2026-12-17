//! Generated walks of `wide_snap_async` (or `$RAFTRS_MODEL`): how many reach a node that has
//! persisted a snapshot its applied index has not reached (the input space behind R-08), and
//! what the strict trace check says of each. Needs `spock` on the PATH or `$SPOCK_BIN`.
//!
//! Two replays per walk. The first is the driver alone: it names the step of first reach, with
//! no oracle. The second is `harness::replay`, strict, with every input probed unless
//! `RAFTRS_PROBES=0`: an unprobed walk checks only the steps `spock walk` took, a probed one
//! also takes every input the model enables or disables in each state (the refusals).
//!
//! A walk, or a probe, that campaigns in that state aborts in the vendor's fatal scan error:
//! reported as a known-bug abort (R-08), never as a pass. A walk the driver ends with
//! MemStorage's out-of-date snapshot error is counted apart, as a driver gap. Any other panic,
//! and any failing verdict, fails the test.

mod common;

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use harness::{Applied, Target, Verdict, Witness};
use raftrs_driver::generated::{Data, Driver};
use raftrs_driver::{Instance, RaftRs};

use common::{Impl, probes, root};

const R08: &str = "error scanning unapplied entries";
/// The error raft-rs prints with it: the scan hit compacted storage.
const R08_CAUSE: &str = "Store(Compacted)";
/// The driver's `Broken` error when MemStorage refuses a snapshot at an index it already
/// holds (a leader's snapshot at index 1 had term 0, a second one at index 1 has term 1): a
/// model and driver gap of the snapshot path that `wide_snap` has too, which is not R-08.
const OUT_OF_DATE: &str = "snapshot out of date";

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

fn is_r08(text: &str) -> bool {
    text.contains(R08) && text.contains(R08_CAUSE)
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| p.downcast_ref::<&str>().copied())
        .unwrap_or("a panic")
        .to_string()
}

/// Whether some node's applied index is behind the snapshot it persisted: its log starts
/// with `k` Gone entries (first index `k + 1`), it committed them, and `applied < k`.
fn snapshot_unapplied(target: &Impl) -> bool {
    let observed = target.0.observe().expect("observe");
    observed.node.is_some_and(|nodes| {
        nodes.0.values().any(|r| {
            let gone = r.log.iter().take_while(|e| e.data == Data::Gone).count() as i64;
            gone > 0 && r.applied < gone && r.commit >= gone
        })
    })
}

/// Walk seeds of the model, each replayed twice as the module says.
#[test]
fn walks_reach_the_snapshot_before_apply() {
    let model = std::env::var("RAFTRS_MODEL").unwrap_or_else(|_| "wide_snap_async".into());
    let instance = Instance::of_model(&model).expect("an instance the driver runs");
    let spec = root().join("specs/raftrs/raftrs.spock");
    let (n, first, steps): (u64, u64, u32) = (
        env("RAFTRS_WALKS", 5),
        env("RAFTRS_SEED0", 0),
        env("RAFTRS_STEPS", 60),
    );
    let probed = std::env::var("RAFTRS_PROBES").as_deref() != Ok("0");
    let (mut reached, mut aborted, mut gaps, mut failed, mut bad) = (0, 0, 0, vec![], vec![]);
    for seed in first..first + n {
        let inputs = harness::shrink::walk(&spec, &model, seed, steps)
            .expect("spock walk")
            .0;
        // The driver alone.
        let mut target = Impl(RaftRs::start(instance).expect("start raft-rs"));
        let mut reach = None;
        let mut abort = None;
        for (k, i) in inputs.iter().enumerate() {
            match catch_unwind(AssertUnwindSafe(|| target.apply(i))) {
                Ok(Ok(Applied::Took)) if reach.is_none() && snapshot_unapplied(&target) => {
                    reach = Some(k + 1)
                }
                Ok(_) => {}
                Err(p) => {
                    abort = Some((k + 1, panic_text(&p)));
                    break;
                }
            }
        }
        reached += usize::from(reach.is_some());
        // The oracle.
        let w = Witness {
            action: format!("walk {seed}"),
            inputs: inputs.clone(),
            probe: None,
        };
        let start = Impl(RaftRs::start(instance).expect("start raft-rs"));
        let ps = if probed { probes(&model) } else { vec![] };
        let verdict = catch_unwind(AssertUnwindSafe(|| {
            harness::replay(&spec, &model, start, &w, &ps, true, &mut HashSet::new())
                .expect("spock")
        }));
        let shown = match (&verdict, &abort) {
            (Ok(v), None) => format!("{v}"),
            // In a step of the walk (the driver alone panics there too) or in a probe.
            (Err(p), _) if is_r08(&panic_text(p)) => {
                aborted += 1;
                let at = if abort.is_some() {
                    "walk step"
                } else {
                    "probe"
                };
                format!("KNOWN-BUG ABORT R-08 ({at})")
            }
            (Err(p), _) if panic_text(p).contains(OUT_OF_DATE) => {
                gaps += 1;
                "KNOWN-DRIVER-GAP snapshot out of date".to_string()
            }
            (Err(p), _) => {
                bad.push(seed);
                format!("UNEXPECTED PANIC {}", panic_text(p))
            }
            (Ok(v), Some(_)) => {
                bad.push(seed);
                format!("{v} but the driver alone panicked")
            }
        };
        if let Ok(Verdict::Fail(f)) = &verdict {
            eprintln!("SNAPAPPLY-DETAIL seed={seed} {}", f.detail);
            failed.push(seed);
        }
        eprintln!(
            "SNAPAPPLY-WALK model={model} seed={seed} steps={} probed={probed} reached_at={} abort_at={} verdict={shown}",
            inputs.len(),
            reach.map_or("-".into(), |k| k.to_string()),
            abort.as_ref().map_or("-".into(), |(k, _)| k.to_string()),
        );
    }
    eprintln!(
        "SNAPAPPLY-SUMMARY model={model} walks={n} probed={probed} reached={reached} known_bug_aborts={aborted} failed={} unexpected={} driver_gaps={gaps}",
        failed.len(),
        bad.len()
    );
    assert!(failed.is_empty(), "failed walks: {failed:?}");
    assert!(bad.is_empty(), "unexpected panics in walks: {bad:?}");
    // The out-of-date gap is a bounded, known driver limit (its rate is in the summary), not a
    // pass: more of it than RAFTRS_MAX_DRIVER_GAPS means the snapshot path drifted.
    let max_gaps: usize = env("RAFTRS_MAX_DRIVER_GAPS", 0);
    assert!(
        gaps <= max_gaps,
        "{gaps} walks hit the snapshot-out-of-date driver gap, more than {max_gaps}"
    );
    if std::env::var("RAFTRS_REQUIRE_REACH").as_deref() == Ok("1") {
        assert!(
            reached > 0,
            "no walk reached a persisted, unapplied snapshot"
        );
    }
}
