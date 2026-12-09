//! Candidate 1: a conf change that `append_entry` refuses for its size still sets
//! `pending_conf_index`, so the next valid conf change is silently turned into an empty
//! normal entry and the proposal returns Ok.

use raft::eraftpb::ConfState;
use raft::Error;
use raftrs_repro::{add_learner, Cluster};

#[test]
fn dropped_conf_change_blocks_the_next_one() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |cfg| cfg.max_uncommitted_size = 16);
    c.elect(1);

    // Fill the uncommitted budget: the first entry is always accepted.
    c.node(1).propose(vec![], vec![0u8; 32]).unwrap();
    let last = c.node(1).raft.raft_log.last_index();
    let before = c.node(1).raft.pending_conf_index;

    // The conf change does not fit and is dropped...
    let r = c.node(1).propose_conf_change(vec![], add_learner(4));
    assert!(matches!(r, Err(Error::ProposalDropped)), "{r:?}");
    assert_eq!(c.node(1).raft.raft_log.last_index(), last, "nothing appended");
    // ...but it still claimed the index it would have had.
    assert_ne!(c.node(1).raft.pending_conf_index, before);
    assert_eq!(c.node(1).raft.pending_conf_index, last + 1);

    // Everything commits and applies; no conf change is in the log.
    c.stabilize();
    assert_eq!(c.node(1).raft.raft_log.applied, last);
    assert!(c.node(1).raft.has_pending_conf(), "a phantom pending conf change");

    // The retry is accepted (Ok) but replaced by an empty normal entry.
    c.node(1).propose_conf_change(vec![], add_learner(4)).unwrap();
    c.stabilize();
    let cs: ConfState = c.node(1).raft.prs().conf().to_conf_state();
    assert!(
        !cs.learners.contains(&4),
        "BUG NOT REPRODUCED: the retried conf change took effect: {cs:?}"
    );

    // A third attempt works, once the empty entry at the phantom index has applied.
    c.node(1).propose_conf_change(vec![], add_learner(4)).unwrap();
    c.stabilize();
    let cs = c.node(1).raft.prs().conf().to_conf_state();
    assert!(cs.learners.contains(&4), "{cs:?}");
}
