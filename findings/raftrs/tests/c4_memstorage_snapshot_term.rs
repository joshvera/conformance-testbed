//! Candidate 4: `MemStorage::snapshot(request_index)` builds its snapshot at the commit
//! index, then raises the index to `request_index` while keeping the commit's term. A
//! follower's `request_snapshot` asks for its last index, which can be above the leader's
//! commit; it then installs a snapshot whose (index, term) matches no entry, and treats an
//! uncommitted index as committed.

use raft::eraftpb::{ConfState, Entry, MessageType};
use raft::storage::MemStorage;
use raft::Storage;
use raftrs_repro::Cluster;

fn entry(index: u64, term: u64) -> Entry {
    Entry {
        index,
        term,
        ..Default::default()
    }
}

#[test]
fn memstorage_snapshot_above_commit_takes_the_commit_term() {
    let s = MemStorage::new_with_conf_state(ConfState::from((vec![1], vec![])));
    s.wl()
        .append(&[entry(1, 1), entry(2, 2), entry(3, 2)])
        .unwrap();
    s.wl().mut_hard_state().commit = 1;
    let snap = s.snapshot(3, 2).unwrap();
    let meta = snap.get_metadata();
    assert_eq!(meta.index, 3);
    assert_eq!(s.term(3).unwrap(), 2);
    assert_eq!(meta.term, 1, "BUG NOT REPRODUCED: snapshot term {}", meta.term);
}

#[test]
fn follower_installs_a_snapshot_of_an_uncommitted_index_with_the_wrong_term() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |_| {});
    c.elect(1); // term 1
    c.node(1).propose(vec![], b"a".to_vec()).unwrap();
    c.stabilize();
    // Node 2 wins term 2. Its empty entry n (term 2) reaches node 3, but no ack reaches
    // the leader, so its commit stays in term 1.
    c.node(2).campaign().unwrap();
    c.handle_ready(2);
    c.deliver();
    for id in [1, 3] {
        c.handle_ready(id);
    }
    c.deliver(); // votes
    assert_eq!(c.node(2).raft.state, raft::StateRole::Leader);
    let term = c.node(2).raft.term;
    let n = c.node(2).raft.raft_log.last_index();
    c.handle_ready(2);
    c.deliver_if(|m| m.to == 3);
    c.handle_ready(3);
    c.queue.clear(); // drop node 3's ack
    let leader_commit = c.node(2).raft.raft_log.committed;
    assert!(leader_commit < n);
    assert_eq!(c.node(3).raft.raft_log.term(n).unwrap(), term);

    // Node 3 requests a snapshot at its last index n (its term is the current term).
    c.node(3).request_snapshot().unwrap();
    c.handle_ready(3);
    c.deliver(); // the reject with request_snapshot = n reaches the leader
    c.handle_ready(2);
    let snap_msg = c
        .queue
        .iter()
        .find(|m| m.get_msg_type() == MessageType::MsgSnapshot)
        .expect("leader sends a snapshot")
        .clone();
    let meta = snap_msg.get_snapshot().get_metadata().clone();
    assert_eq!(meta.index, n);
    assert_ne!(
        meta.term,
        c.node(2).raft.raft_log.term(n).unwrap(),
        "BUG NOT REPRODUCED: snapshot term matches the leader's log"
    );

    // Node 3 installs it: it now holds index n as committed with a term no leader wrote.
    c.deliver_if(|m| m.to == 3);
    c.handle_ready(3);
    assert_eq!(c.node(3).raft.raft_log.committed, n);
    assert!(c.node(2).raft.raft_log.committed < n, "leader has not committed n");
    assert_ne!(c.node(3).raft.raft_log.term(n).unwrap(), term);
}
