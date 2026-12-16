//! Local RawNode reproductions of ReFlex findings 1–3, 6–8.
//! See the findings README for the host assumptions and upstream pin.
use std::panic::{catch_unwind, AssertUnwindSafe};

use raft::eraftpb::{ConfState, Entry, Message, MessageType, Snapshot};
use raft::storage::MemStorage;
use raft::{RawNode, StateRole, Storage};
use raftrs_repro::{config, panic_text, remove_node, Cluster};
use slog::{o, Discard, Logger};

fn expect_abort(reason: &str, step: impl FnOnce()) {
    let err = catch_unwind(AssertUnwindSafe(step)).expect_err("BUG NOT REPRODUCED: no panic");
    let text = panic_text(&err);
    assert!(text.contains(reason), "unexpected panic: {text}");
}

#[test]
fn r02_restart_with_applied_ahead_of_durable_commit() {
    let store = MemStorage::new_with_conf_state(ConfState::from((vec![1], vec![])));
    let entries: Vec<_> = (1..=3)
        .map(|index| Entry {
            index,
            term: 1,
            ..Default::default()
        })
        .collect();
    store.wl().append(&entries).unwrap();
    // The application saved index 3 but did not save the LightReady commit update.
    store.wl().mut_hard_state().term = 1;
    store.wl().mut_hard_state().commit = 2;
    let mut cfg = config(1);
    cfg.applied = 3;
    let mut node = RawNode::new(&cfg, store, &Logger::root(Discard, o!())).unwrap();
    let rd = node.ready();
    expect_abort(
        "applied(3) is out of range [prev_applied(3), committed(2)]",
        || {
            node.advance(rd);
        },
    );
}

#[test]
fn r03_empty_read_index_after_current_term_commit() {
    let mut c = Cluster::new(&[1], &[], |_| {});
    c.elect(1);
    let node = c.node(1);
    assert_eq!(node.raft.raft_log.committed, 1);
    // Unlike read_index(), this deliberately exercises the empty-input boundary.
    let mut request = Message::default();
    request.set_msg_type(MessageType::MsgReadIndex);
    expect_abort(
        "index out of bounds: the len is 0 but the index is 0",
        || {
            let _ = node.step(request);
        },
    );
}

#[test]
fn r04_lower_priority_pre_vote_rejected_at_term_zero() {
    let mut c = Cluster::new(&[1, 2], &[], |cfg| {
        cfg.pre_vote = true;
        cfg.priority = cfg.id as i64;
    });
    c.node(1).campaign().unwrap();
    c.handle_ready(1);
    let vote = c.queue.pop_front().unwrap();
    assert_eq!(vote.get_msg_type(), MessageType::MsgRequestPreVote);
    assert_eq!((vote.from, vote.to, vote.term), (1, 2, 1));
    assert_eq!(c.node(2).raft.term, 0);
    expect_abort(
        "term should be set when sending MsgRequestPreVoteResponse",
        || {
            let _ = c.node(2).step(vote);
        },
    );
}

#[test]
fn r05_removed_leader_commits_the_already_persisted_suffix() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |_| {});
    c.elect(1);
    c.node(1)
        .propose_conf_change(vec![], remove_node(1))
        .unwrap();
    c.handle_ready(1);
    c.deliver();
    c.handle_ready(2);
    c.handle_ready(3);
    let removal_acks = std::mem::take(&mut c.queue);

    // Persist index 3 before applying index 2. This avoids c3's earlier
    // on_persist_entries panic and isolates the maybe_commit path.
    c.node(1).propose(vec![], b"suffix".to_vec()).unwrap();
    c.handle_ready(1);
    c.deliver();
    c.handle_ready(2);
    c.handle_ready(3);
    let mut suffix_acks = std::mem::replace(&mut c.queue, removal_acks);
    c.deliver();
    assert_eq!(c.node(1).raft.raft_log.committed, 2);
    c.handle_ready(1);
    let node = c.node(1);
    assert_eq!(
        node.raft.state,
        StateRole::Leader,
        "BUG NOT REPRODUCED: stepped down"
    );
    assert!(node.raft.prs().get(1).is_none());
    for id in [2, 3] {
        let ack = suffix_acks.pop_front().unwrap();
        assert_eq!(ack.get_msg_type(), MessageType::MsgAppendResponse);
        assert_eq!((ack.from, ack.index, ack.reject), (id, 3, false));
        if id == 2 {
            node.step(ack).unwrap();
            assert_eq!(node.raft.raft_log.committed, 2);
        } else {
            expect_abort("None", || {
                let _ = node.step(ack);
            });
            assert_eq!(node.raft.raft_log.committed, 3);
        }
    }
}

#[test]
fn r07_former_leader_steps_down_before_applying_its_removal() {
    let mut c = Cluster::new(&[1, 2, 3], &[], |_| {});
    c.elect(1);
    c.node(1)
        .propose_conf_change(vec![], remove_node(1))
        .unwrap();
    c.handle_ready(1);
    c.deliver();
    c.handle_ready(2);
    c.handle_ready(3);
    c.deliver();
    assert_eq!(c.node(1).raft.raft_log.committed, 2);
    let mut beat = Message {
        from: 2,
        to: 1,
        term: 2,
        commit: 2,
        ..Default::default()
    };
    beat.set_msg_type(MessageType::MsgHeartbeat);
    c.node(1).step(beat).unwrap();
    assert_eq!(c.node(1).raft.state, StateRole::Follower);
    c.handle_ready(1);
    c.queue.clear();
    assert!(c.node(1).raft.prs().get(1).is_none());
    c.node(1)
        .campaign()
        .expect("BUG NOT REPRODUCED: campaign rejected");
    assert_eq!(
        c.node(1).raft.state,
        StateRole::Candidate,
        "BUG NOT REPRODUCED"
    );
    c.handle_ready(1);
    c.deliver();
    c.handle_ready(2);
    c.handle_ready(3);
    assert_eq!(c.queue.len(), 2);
    assert!(c
        .queue
        .iter()
        .all(|m| m.get_msg_type() == MessageType::MsgRequestVoteResponse && !m.reject));
    expect_abort("None", || c.deliver());
}

#[test]
fn r08_campaign_between_snapshot_persistence_and_apply() {
    let mut c = Cluster::new(&[1, 2], &[], |_| {});
    let node = c.node(1);
    let mut snap = Snapshot::default();
    let meta = snap.mut_metadata();
    meta.index = 5;
    meta.term = 1;
    meta.set_conf_state(ConfState::from((vec![1, 2], vec![])));
    let mut msg = Message {
        from: 2,
        to: 1,
        term: 1,
        ..Default::default()
    };
    msg.set_msg_type(MessageType::MsgSnapshot);
    msg.set_snapshot(snap);
    node.step(msg).unwrap();
    let rd = node.ready();
    node.store()
        .wl()
        .apply_snapshot(rd.snapshot().clone())
        .unwrap();
    node.store().wl().set_hardstate(rd.hs().unwrap().clone());
    node.advance_append(rd);
    assert_eq!(node.store().first_index().unwrap(), 6);
    assert_eq!(node.raft.raft_log.applied, 0);
    expect_abort(
        "error scanning unapplied entries [1, 6): Store(Compacted)",
        || {
            let _ = node.campaign();
        },
    );
}
