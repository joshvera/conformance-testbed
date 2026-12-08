//! Candidate 3: a leader that applies its own removal stays leader with no progress of
//! its own (`post_conf_change` returns early, TODO "untested"). Two consequences:
//! (a) if its Ready also carries new entries, `advance` panics in `on_persist_entries`
//!     unwrapping the leader's own progress;
//! (b) otherwise it keeps heartbeating the remaining voters, so they never elect a new
//!     leader, and it drops every proposal: the group is unavailable until the
//!     application stops the removed node. etcd-io/raft has `StepDownOnRemoval` for this.

use std::panic::{catch_unwind, AssertUnwindSafe};

use raft::StateRole;
use raftrs_repro::{remove_node, Cluster};

#[test]
fn removed_leader_panics_persisting_entries_in_the_same_ready() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |_| {});
    c.elect(1);
    c.node(1).propose_conf_change(vec![], remove_node(1)).unwrap();
    let k = c.node(1).raft.raft_log.last_index();

    // Replicate the removal and let the acks commit it on the leader, without a leader Ready.
    c.handle_ready(1);
    c.deliver();
    c.handle_ready(2);
    c.handle_ready(3);
    c.deliver();
    assert_eq!(c.node(1).raft.raft_log.committed, k);

    // A client proposal arrives before the leader handles that Ready (still a member).
    c.node(1).propose(vec![], b"x".to_vec()).unwrap();

    // The Ready holds committed entry k (the removal) and new entry k+1. Applying k,
    // then advance -> on_persist_entries(k+1) -> prs.get_mut(self).unwrap() on None.
    let r = catch_unwind(AssertUnwindSafe(|| c.handle_ready(1)));
    let err = r.expect_err("BUG NOT REPRODUCED: no panic");
    assert!(raftrs_repro::panic_text(&err).contains("None"));
}

#[test]
fn removed_leader_wedges_the_group() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |cfg| cfg.check_quorum = true);
    c.elect(1);
    c.node(1).propose_conf_change(vec![], remove_node(1)).unwrap();
    c.stabilize();
    assert!(!c.node(1).raft.prs().conf().voters().contains(1));
    assert!(c.node(1).raft.prs().get(1).is_none());

    // Ten election timeouts later, node 1 still leads {2, 3}.
    c.tick_all(100);
    assert_eq!(c.node(1).raft.state, StateRole::Leader, "BUG NOT REPRODUCED");
    assert_eq!(c.leaders(), vec![1]);
    assert_eq!(c.node(2).raft.leader_id, 1);
    assert_eq!(c.node(3).raft.leader_id, 1);

    // Proposals go nowhere: dropped at node 1, also when forwarded by a follower.
    let committed = c.node(2).raft.raft_log.committed;
    assert!(c.node(1).propose(vec![], b"a".to_vec()).is_err());
    c.node(2).propose(vec![], b"b".to_vec()).unwrap(); // forwarded to node 1, dropped there
    c.tick_all(20);
    assert_eq!(c.node(2).raft.raft_log.committed, committed);
}
