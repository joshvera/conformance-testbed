//! What the eval and coverage tests share: raft-rs as a [`Target`].

use std::path::{Path, PathBuf};

use harness::{Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Applied, CC, Change, Driver, Node, dispatch};
use serde_json::Value;

#[derive(Clone)]
pub struct Impl(pub RaftRs);

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action = Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        Ok(
            match dispatch(&mut self.0, &action).map_err(harness::from_generated!(raftrs_driver::generated::DriverError))? {
                Applied::Took => harness::Applied::Took,
                Applied::Refused(why) => harness::Applied::Refused(why),
                Applied::Unsupported(why) => harness::Applied::Unsupported(why),
            },
        )
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(raftrs_driver::generated::DriverError))?;
        serde_json::to_value(observed).map_err(|e| harness::DriverError::Broken(e.to_string()))
    }

    /// The driver's views (`harness::views`) with `RAFTRS_VIEWS=1`; off by default, so the
    /// pre-registered eval (eval/raftrs/RULE.md) runs as frozen.
    fn views(&self) -> Result<Vec<harness::views::View>, harness::DriverError> {
        if std::env::var("RAFTRS_VIEWS").as_deref() != Ok("1") {
            return Ok(vec![]);
        }
        Ok(self
            .0
            .views()
            .map_err(harness::from_generated!(raftrs_driver::generated::DriverError))?
            .into_iter()
            .map(|(name, fields)| harness::views::View { name, fields })
            .collect())
    }
}

/// The inputs a test chooses (`Action::all()`); deliver and drop are the network's, enabled
/// exactly when it holds the message, in the model and in the driver. `wide` has no restart.
pub fn probes(model: &str) -> Vec<Input> {
    Action::all()
        .iter()
        .filter(|a| model != "wide" || !matches!(a, Action::Restart { .. }))
        // Compaction and the snapshot inputs are in wide_snap's next only.
        .filter(|a| {
            model == "wide_snap"
                || !matches!(
                    a,
                    Action::Compact { .. }
                        | Action::RequestSnapshot { .. }
                        | Action::SnapUnavailable { .. }
                        | Action::ReportSnapshot { .. }
                        | Action::ReportUnreachable { .. }
                )
        })
        .filter(|a| model == "wide_multi" || !matches!(a, Action::ProposePair { .. }))
        // Five conf changes per node stand for the 28 (a simple add and remove, entering a
        // joint config with and without auto-leave, leaving): probing each input in each state
        // costs a replay, and the CC's kind and size are what the checks read.
        .filter(|a| match a {
            Action::ProposeCc { c, .. } | Action::ProposePair { c, .. } => matches!(
                c,
                CC::Simple(ch) if matches!(**ch, Change::AddVoter(Node::N3) | Change::Remove(Node::N3))
            ) || matches!(
                c,
                CC::Joint { ch, auto } if matches!((&**ch, auto), (Change::AddLearner(Node::N3), true) | (Change::Remove(Node::N1), false))
            ) || matches!(c, CC::Leave),
            _ => true,
        })
        // Applying on demand is in wide_async's next only.
        .filter(|a| model == "wide_async" || !matches!(a, Action::ApplyEntries { .. }))
        // The Config setters are in wide_config's next only.
        .filter(|a| {
            model == "wide_config"
                || !matches!(
                    a,
                    Action::SetCheckQuorum { .. }
                        | Action::SetSkipBcast { .. }
                        | Action::SetPriority { .. }
                )
        })
        // The inflight window's inputs are in wide_inflight's next only.
        .filter(|a| {
            model == "wide_inflight"
                || !matches!(
                    a,
                    Action::AdjustInflight { .. } | Action::FreeBuffers { .. }
                )
        })
        // Batching, the storage's fetches and persisting are in wide_batch's, wide_fetch's and
        // wide_persist's next only.
        .filter(|a| model == "wide_batch" || !matches!(a, Action::SetBatchAppend { .. }))
        .filter(|a| {
            model == "wide_fetch"
                || !matches!(a, Action::SetUnavailable { .. } | Action::Fetched { .. })
        })
        .filter(|a| model == "wide_persist" || !matches!(a, Action::Persist { .. }))
        // Group commit's inputs are in wide_group's next only.
        .filter(|a| {
            model == "wide_group"
                || !matches!(
                    a,
                    Action::EnableGroupCommit { .. }
                        | Action::AssignGroup { .. }
                        | Action::ClearGroups { .. }
                )
        })
        .map(|a| Input {
            action: a.name().to_string(),
            args: a.args(),
        })
        .collect()
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}
