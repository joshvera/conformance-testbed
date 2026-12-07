//! Testbed audit (conformance-testbed `harness::audit`): every field of a node, as
//! `path=value` pairs in a fixed order. A child module of `raft`, so it reads private fields;
//! declared near the top of raft.rs so the frozen mutants' patches (which name lines far
//! below) still apply, with an offset of three lines.

use super::*;

impl<T: Storage> Raft<T> {
    /// Every field of the node (not the logger), one `path=value` line each.
    pub fn audit_fields(&self) -> Vec<(String, String)> {
        let r = &self.r;
        let mut out: Vec<(String, String)> = vec![];
        let mut put = |k: &str, v: String| out.push((k.to_string(), v));
        put("id", r.id.to_string());
        put("term", r.term.to_string());
        put("vote", r.vote.to_string());
        put("read_states", format!("{:?}", r.read_states));
        put("raft_log.committed", r.raft_log.committed.to_string());
        put("raft_log.persisted", r.raft_log.persisted.to_string());
        put("raft_log.applied", r.raft_log.applied.to_string());
        put("raft_log.unstable", format!("{:?}", r.raft_log.unstable));
        put(
            "raft_log.max_apply_unpersisted_log_limit",
            r.raft_log.max_apply_unpersisted_log_limit.to_string(),
        );
        put("raft_log.last_index", r.raft_log.last_index().to_string());
        put("max_inflight", r.max_inflight.to_string());
        put("max_msg_size", r.max_msg_size.to_string());
        put("pending_request_snapshot", r.pending_request_snapshot.to_string());
        put("state", format!("{:?}", r.state));
        put("promotable", r.promotable.to_string());
        put("leader_id", r.leader_id.to_string());
        put("lead_transferee", format!("{:?}", r.lead_transferee));
        put("pending_conf_index", r.pending_conf_index.to_string());
        put("read_only", format!("{:?}", r.read_only));
        put(
            "pending_read_index_messages",
            format!("{:?}", r.pending_read_index_messages),
        );
        put("election_elapsed", r.election_elapsed.to_string());
        put("heartbeat_elapsed", r.heartbeat_elapsed.to_string());
        put("check_quorum", r.check_quorum.to_string());
        put("pre_vote", r.pre_vote.to_string());
        put("skip_bcast_commit", r.skip_bcast_commit.to_string());
        put("batch_append", r.batch_append.to_string());
        put("disable_proposal_forwarding", r.disable_proposal_forwarding.to_string());
        put("min_election_timeout", r.min_election_timeout.to_string());
        put("max_election_timeout", r.max_election_timeout.to_string());
        put("max_committed_size_per_ready", r.max_committed_size_per_ready.to_string());
        put("heartbeat_timeout", r.heartbeat_timeout.to_string());
        put("election_timeout", r.election_timeout.to_string());
        put(
            "randomized_election_timeout",
            r.randomized_election_timeout.to_string(),
        );
        put("priority", r.priority.to_string());
        let u = &r.uncommitted_state;
        put(
            "uncommitted_state",
            format!(
                "max={} size={} tail={}",
                u.max_uncommitted_size, u.uncommitted_size, u.last_log_tail_index
            ),
        );
        put("msgs", format!("{:?}", self.msgs));
        let mut ids: Vec<u64> = self.prs.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        for id in ids {
            let p = self.prs.get(id).expect("listed");
            put(&format!("prs[{id}]"), format!("{p:?}"));
        }
        let mut votes: Vec<(u64, bool)> = self.prs.votes().iter().map(|(k, v)| (*k, *v)).collect();
        votes.sort_unstable();
        put("prs.votes", format!("{votes:?}"));
        put("prs.conf", format!("{:?}", self.prs.conf()));
        put("prs.group_commit", self.prs.group_commit().to_string());
        put("prs.max_inflight", self.prs.max_inflight().to_string());
        out
    }
}
