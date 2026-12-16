//! ReFlex findings 9 and 10. Compare client-visible answers and applied
//! commands, not just the leaders' volatile logs.
use raft::eraftpb::{Entry, MessageType};
use raft::StateRole;
use raftrs_repro::Cluster;

fn partitioned_reads(retry: &[u8]) -> Vec<(Vec<u8>, u64)> {
    let mut c = Cluster::new(&[1, 2, 3], &[], |_| {});
    c.elect(1);
    c.node(1).read_index(b"X".to_vec());
    c.handle_ready(1);
    c.deliver();
    c.handle_ready(2);
    c.handle_ready(3);
    let delayed = c.queue.pop_back().unwrap();
    assert_eq!(delayed.get_msg_type(), MessageType::MsgHeartbeatResponse);
    assert_eq!((delayed.from, delayed.to), (3, 1));
    assert_eq!(delayed.get_context(), b"X");
    c.deliver();
    let first = c.node(1).ready();
    assert_eq!(first.read_states().len(), 1);
    assert_eq!(first.read_states()[0].request_ctx, b"X");
    assert_eq!(first.read_states()[0].index, 1);
    c.node(1).advance(first);

    // Keep node 1 and its local state alive but cut all traffic to it.
    let old = c.nodes.remove(&1).unwrap();
    c.elect(2);
    c.node(2).propose(vec![], b"new".to_vec()).unwrap();
    c.stabilize();
    for id in [2, 3] {
        assert_eq!(c.node(id).raft.raft_log.committed, 3);
    }
    c.nodes.insert(1, old);
    let node = c.node(1);
    assert_eq!(node.raft.raft_log.committed, 1);
    node.read_index(b"Y".to_vec());
    node.read_index(retry.to_vec());
    // No heartbeat sent by either new read reaches another voter.
    assert_eq!(node.raft.ready_read_count(), 0);
    node.step(delayed).unwrap();
    node.ready()
        .take_read_states()
        .into_iter()
        .map(|r| (r.request_ctx, r.index))
        .collect()
}

#[test]
fn r01_delayed_echo_releases_a_read_below_the_prior_quorum_commit() {
    assert!(
        partitioned_reads(b"Z").is_empty(),
        "fresh retry must stay pending"
    );
    assert_eq!(
        partitioned_reads(b"X"),
        [(b"Y".to_vec(), 1), (b"X".to_vec(), 1)],
        "BUG NOT REPRODUCED: reused context did not release both stale reads"
    );
}

// Make the writes readable in the leader's cache, but never acknowledge fsync.
// The learner, in contrast, persists its appends before returning acknowledgments.
fn early_send(c: &mut Cluster) {
    let node = c.node(1);
    let mut rd = node.ready();
    let early = rd.take_messages();
    assert!(
        early
            .iter()
            .any(|m| m.to == 2 && m.get_msg_type() == MessageType::MsgAppend),
        "BUG NOT REPRODUCED: append withheld until persistence"
    );
    node.store().wl().append(rd.entries()).unwrap();
    if let Some(hs) = rd.hs() {
        node.store().wl().set_hardstate(hs.clone());
    }
    node.advance_append_async(rd);
    for m in early {
        c.node(2).step(m).unwrap();
    }
    c.handle_ready(2);
}

// Track both Ready and LightReady deliveries to the application after restart.
fn apply_after_restart(c: &mut Cluster) -> [Vec<Entry>; 2] {
    let mut applied = [vec![], vec![]];
    for _ in 0..20 {
        for (id, log) in [1, 2].into_iter().zip(&mut applied) {
            let node = c.node(id);
            if !node.has_ready() {
                continue;
            }
            let mut rd = node.ready();
            let mut messages = rd.take_messages();
            node.store().wl().append(rd.entries()).unwrap();
            if let Some(hs) = rd.hs() {
                node.store().wl().set_hardstate(hs.clone());
            }
            messages.extend(rd.take_persisted_messages());
            log.extend(rd.take_committed_entries());
            let mut light = node.advance(rd);
            log.extend(light.take_committed_entries());
            node.advance_apply();
            messages.extend(light.take_messages());
            c.queue.extend(messages);
        }
        if c.queue.is_empty() {
            return applied;
        }
        for m in std::mem::take(&mut c.queue) {
            c.node(m.to).step(m).unwrap();
        }
    }
    panic!("replication did not settle");
}

#[test]
fn f10_lost_term_leaves_the_learner_applying_a_different_command() {
    let mut c = Cluster::new(&[1], &[2], |_| {});
    c.node(1).campaign().unwrap();
    c.node(1).propose(vec![], b"X".to_vec()).unwrap();
    early_send(&mut c); // probe
    c.deliver();
    early_send(&mut c); // X
    assert_eq!(c.node(2).raft.raft_log.last_index(), 2);
    assert_eq!(c.node(2).raft.raft_log.committed, 0);

    // Crash: only node 1 loses its unflushed cache. Its durable state still
    // consists solely of the original configuration. Drop the stale ack.
    c.queue.clear();
    let mut fresh = Cluster::new(&[1], &[2], |_| {});
    c.nodes.insert(1, fresh.nodes.remove(&1).unwrap());
    c.node(1).campaign().unwrap();
    assert_eq!(c.node(1).raft.state, StateRole::Leader);
    assert_eq!(c.node(1).raft.term, 1);
    c.node(1).propose(vec![], b"Y".to_vec()).unwrap();
    let [leader, learner] = apply_after_restart(&mut c);
    for log in [&leader, &learner] {
        assert_eq!(log.len(), 2, "BUG NOT REPRODUCED: missing application");
        assert_eq!((log[1].index, log[1].term), (2, 1));
    }
    assert_eq!(leader[1].get_data(), b"Y");
    assert_eq!(
        learner[1].get_data(),
        b"X",
        "BUG NOT REPRODUCED: learner lost X"
    );
}
