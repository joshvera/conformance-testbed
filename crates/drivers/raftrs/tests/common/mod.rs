//! What the eval and coverage tests share: raft-rs as a [`Target`].

use std::path::{Path, PathBuf};

use harness::{Input, Target};
use raftrs_driver::RaftRs;
use raftrs_driver::generated::{Action, Applied, CC, Change, Driver, Node, dispatch};
use serde_json::Value;

#[derive(Clone)]
pub struct Impl(pub RaftRs);

/// The node whose MemStorage and App an input uses (the model's `self.disk[n]`, `self.app[n]`): its node
/// argument, a delivered message's receiver, and none for a dropped message.
fn written(input: &Input) -> Option<Node> {
    let arg = match input.action.as_str() {
        "State::drop" => return None,
        "State::deliver" | "State::deliver_echo" => &input.args[0]["to"],
        _ => &input.args[0],
    };
    serde_json::from_value(arg.clone()).ok()
}

impl Target for Impl {
    fn apply(&mut self, input: &Input) -> Result<harness::Applied, harness::DriverError> {
        let action =
            Action::from_step(&input.action, &input.args).map_err(harness::DriverError::Broken)?;
        let generated = harness::from_generated!(raftrs_driver::generated::DriverError);
        let node = written(input);
        // A restart reads n's MemStorage back first (the model's `load`), a crash the write it
        // kept (`crash`).
        let loaded = match (&node, &action) {
            (Some(n), Action::Restart { .. }) => Some(self.0.saved(n).map_err(generated)?),
            (Some(n), Action::Crash { k, .. }) => self.0.cut(n, *k),
            _ => None,
        };
        let applied = match dispatch(&mut self.0, &action).map_err(generated)? {
            Applied::Took => harness::Applied::Took,
            Applied::Refused(why) => harness::Applied::Refused(why),
            Applied::Unsupported(why) => harness::Applied::Unsupported(why),
        };
        self.0.ops.clear();
        if let (harness::Applied::Took, Some(n)) = (&applied, &node) {
            let on = serde_json::to_value(n).expect("a node");
            if let Some(d) = loaded {
                let res = serde_json::to_value(d).expect("what storage holds");
                let op = match &action {
                    Action::Crash { k, .. } => {
                        serde_json::json!({ "op": "crash", "on": on, "args": [k], "res": res })
                    }
                    _ => serde_json::json!({ "op": "load", "on": on, "res": res }),
                };
                self.0.ops.push(op);
            }
            // The application's `App`: the policy a set_policy input asks for, then what it did
            // with the input's Readys (a `ready` input takes them whatever the policy says).
            if let Action::SetPolicy { p, .. } = &action {
                let p = serde_json::to_value(p).expect("a policy");
                self.0
                    .ops
                    .push(serde_json::json!({ "op": "set", "on": on, "args": [p] }));
            }
            if !matches!(action, Action::Ready { .. }) {
                let res = if self.0.defers(n) { "Defer" } else { "Handle" };
                self.0
                    .ops
                    .push(serde_json::json!({ "op": "handle", "on": on, "res": res }));
            }
            // on_persist_ready: what MemStorage holds is durable (`persist`), before the save.
            if matches!(action, Action::Persist { .. }) {
                self.0
                    .ops
                    .push(serde_json::json!({ "op": "persist", "on": on }));
            }
            let d = self.0.saved(n).map_err(generated)?;
            let args = serde_json::json!([d.term, d.vote, d.commit, d.log]);
            self.0
                .ops
                .push(serde_json::json!({ "op": "save", "on": on, "args": args }));
        }
        Ok(applied)
    }

    /// The `Storage` operations the last input did; `RAFTRS_OPS=0` leaves them unsaid.
    fn ops(&self) -> Option<Value> {
        if std::env::var("RAFTRS_OPS").as_deref() == Ok("0") {
            return None;
        }
        Some(Value::Array(self.0.ops.clone()))
    }

    fn observe(&self) -> Result<Value, harness::DriverError> {
        let observed = self.0.observe().map_err(harness::from_generated!(
            raftrs_driver::generated::DriverError
        ))?;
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
            .map_err(harness::from_generated!(
                raftrs_driver::generated::DriverError
            ))?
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
        .filter(|a| model != "wide" || !matches!(a, Action::Restart { .. } | Action::RestartCorrupt { .. }))
        // A node that is no member campaigns, and a leader that removed itself is proposed to, in
        // wide_removed's next only.
        .filter(|a| {
            model == "wide_removed"
                || !matches!(a, Action::CampaignRemoved { .. } | Action::ProposeRemoved { .. })
        })
        // A crash that keeps part of the cached writes is in wide_persist's next only.
        .filter(|a| model == "wide_persist" || !matches!(a, Action::Crash { .. }))
        // Compaction and the snapshot inputs are in wide_snap's next only.
        .filter(|a| {
            matches!(model, "wide_snap" | "wide_snap_async")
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
        // A leader steps local reads and proposals of no entry or several in wide_local only.
        .filter(|a| model == "wide_local" || !matches!(a, Action::ReadEntries { .. } | Action::ProposeEntries { .. }))
        .filter(|a| model == "wide_defer" || !matches!(a, Action::SetPolicy { .. } | Action::Ready { .. }))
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
        .filter(|a| {
            matches!(model, "wide_async" | "wide_snap_async") || !matches!(a, Action::ApplyEntries { .. })
        })
        // The Config setters are in wide_config's next only.
        .filter(|a| {
            model == "wide_config"
                || !matches!(
                    a,
                    Action::SetCheckQuorum { .. }
                        | Action::SetSkipBcast { .. }
                        | Action::SetPriority { .. }
                        | Action::SetTimeout { .. }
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
        .filter(|a| {
            model == "wide_persist" || !matches!(a, Action::Persist { .. } | Action::SetApplyLimit { .. })
        })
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
