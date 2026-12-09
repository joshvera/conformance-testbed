//! Candidate 2: `Raft::hup` (reached from `RawNode::campaign`) has no promotable check,
//! unlike etcd's `hup`. A node that has applied its own removal can campaign, win the
//! remaining voters, and panic in `become_leader`; a learner can campaign and lead.

use std::panic::{catch_unwind, AssertUnwindSafe};

use raft::StateRole;
use raftrs_repro::{remove_node, Cluster};

#[test]
fn removed_node_campaigns_and_panics_in_become_leader() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |_| {});
    c.elect(1);
    c.node(1).propose_conf_change(vec![], remove_node(3)).unwrap();
    c.stabilize();
    assert!(!c.node(3).raft.promotable(), "node 3 applied its removal");
    assert!(!c.node(3).raft.prs().conf().voters().contains(3));

    // The application asks the removed node to campaign. etcd ignores this.
    c.node(3).campaign().unwrap();
    assert_eq!(
        c.node(3).raft.state,
        StateRole::Candidate,
        "BUG NOT REPRODUCED: unpromotable node did not campaign"
    );

    // Nodes 1 and 2 grant the vote; node 3 wins and unwraps its own missing progress.
    let r = catch_unwind(AssertUnwindSafe(|| c.stabilize()));
    let err = r.expect_err("BUG NOT REPRODUCED: no panic");
    let msg = raftrs_repro::panic_text(&err);
    assert!(msg.contains("None"), "unexpected panic: {msg}");
}

#[test]
fn learner_campaigns_and_becomes_leader() {
    let mut c = Cluster::new(&[1, 2, 3], &[4], |_| {});
    c.elect(1);
    c.node(1).propose(vec![], b"x".to_vec()).unwrap();
    c.stabilize();
    assert!(!c.node(4).raft.promotable());

    c.node(4).campaign().unwrap();
    c.stabilize();
    assert_eq!(
        c.node(4).raft.state,
        StateRole::Leader,
        "BUG NOT REPRODUCED: learner did not become leader"
    );
    assert!(c.node(4).raft.prs().conf().learners().contains(&4));
    assert_eq!(c.leaders(), vec![4]);

    // The learner leader commits a proposal with the voters' acks alone.
    c.node(4).propose(vec![], b"from a learner".to_vec()).unwrap();
    c.stabilize();
    let last = c.node(4).raft.raft_log.last_index();
    assert_eq!(c.node(1).raft.raft_log.committed, last);
}
