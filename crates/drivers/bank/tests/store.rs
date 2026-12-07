//! The store alone, without `spock`: correct sequentially under every seeded bug, and each
//! bug shows when two operations are made to overlap.

use std::time::Duration;

use bank_driver::store::{Bug, Done, Store, Timing};

const SLOW: Timing = Timing {
    hold: Duration::ZERO,
    post: Duration::ZERO,
    window: Duration::from_millis(20),
};

#[test]
fn every_store_is_correct_one_operation_at_a_time() {
    for bug in Bug::ALL {
        let s = Store::new(2, bug);
        assert!(matches!(s.deposit(0, 2, SLOW), Done::Took(2, _)));
        assert!(matches!(s.transfer(0, 1, 1, SLOW), Done::Took((1, 1), _)));
        assert!(matches!(s.transfer(0, 1, 2, SLOW), Done::Refused(_)));
        assert!(matches!(s.deposit(1, 4, SLOW), Done::Refused(_)));
        assert!(matches!(s.audit(SLOW), Done::Took(ref v, _) if v == &vec![1, 1]));
        assert!(!s.manifested(), "{bug:?}");
    }
}

/// Runs `a` and, 5 ms later, `b` on another thread, both on `store`.
fn overlap(store: &Store, a: impl FnOnce(&Store) + Send, b: impl FnOnce(&Store) + Send) {
    std::thread::scope(|s| {
        s.spawn(|| a(store));
        std::thread::sleep(Duration::from_millis(5));
        s.spawn(|| b(store));
    });
}

#[test]
fn each_bug_shows_when_two_operations_overlap() {
    let lost = Store::new(2, Bug::LostUpdate);
    overlap(
        &lost,
        |s| {
            let _ = s.deposit(0, 1, SLOW);
        },
        |s| {
            let _ = s.deposit(0, 1, SLOW);
        },
    );
    assert!(lost.manifested());
    assert!(matches!(lost.audit(Timing::NONE), Done::Took(ref v, _) if v[0] == 1));

    let over = Store::new(2, Bug::Overdraft);
    over.deposit(0, 1, Timing::NONE);
    overlap(
        &over,
        |s| {
            let _ = s.transfer(0, 1, 1, SLOW);
        },
        |s| {
            let _ = s.transfer(0, 1, 1, SLOW);
        },
    );
    assert!(over.manifested());
    assert!(matches!(over.audit(Timing::NONE), Done::Took(ref v, _) if v[0] == -1));

    let torn = Store::new(2, Bug::TornTransfer);
    torn.deposit(0, 2, Timing::NONE);
    overlap(
        &torn,
        |s| {
            let _ = s.transfer(0, 1, 2, SLOW);
        },
        |s| assert!(matches!(s.audit(Timing::NONE), Done::Took(ref v, _) if v == &vec![0, 0])),
    );
    assert!(torn.manifested());

    let right = Store::new(2, Bug::None);
    overlap(
        &right,
        |s| {
            let _ = s.deposit(0, 1, SLOW);
        },
        |s| {
            let _ = s.deposit(0, 1, SLOW);
        },
    );
    assert!(matches!(right.audit(Timing::NONE), Done::Took(ref v, _) if v[0] == 2));
}
