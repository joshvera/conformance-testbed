//! Hinted handoff with anti-entropy: implements `specs/hints/hints.spock`, model `small`
//! (R 4, V 8), with the API of `specs/hints/API_v3.md`.
//!
//! The primary and each replica keep a digest, a commutative hash modulo `modulus`. The
//! spec's `diff[r]` is `(replica_digest(r) - primary_digest()) mod modulus`.

/// Hinted-handoff store: a primary, its replicas, stored hints, the coordinator lease and
/// the maintenance pause flag.
#[derive(Clone, Debug)]
pub struct Store {
    modulus: u32,
    capacity: usize,
    primary: u32,
    replicas: Vec<u32>,
    hints: usize,
    lease: bool,
    paused: bool,
}

/// The `require` of `truncate_hints` that fails, in the spec's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoHints,
    NoLease,
    Paused,
    OutOfSync,
}

impl Store {
    /// Starts the primary at digest 0 with no hints, no lease, not paused. `replicas` gives
    /// each replica's initial digest (reduced modulo `modulus`); `capacity` caps the stored
    /// hints.
    pub fn new(modulus: u32, capacity: usize, replicas: &[u32]) -> Store {
        assert!(modulus > 0, "modulus must be positive");
        Store {
            modulus,
            capacity,
            primary: 0,
            replicas: replicas.iter().map(|&d| d % modulus).collect(),
            hints: 0,
            lease: false,
            paused: false,
        }
    }

    fn add(&self, digest: u32, hash: u32) -> u32 {
        ((u64::from(digest) + u64::from(hash % self.modulus)) % u64::from(self.modulus)) as u32
    }

    /// A write with `hash` reaches the primary and every replica but `lagging`, which
    /// falls behind; a hint is stored for it, up to `capacity`.
    pub fn write(&mut self, lagging: usize, hash: u32) {
        assert!(lagging < self.replicas.len(), "no replica {lagging}");
        self.primary = self.add(self.primary, hash);
        for i in 0..self.replicas.len() {
            if i != lagging {
                self.replicas[i] = self.add(self.replicas[i], hash);
            }
        }
        if self.hints < self.capacity {
            self.hints += 1;
        }
    }

    /// Replica `replica` applies a write with `hash`.
    pub fn deliver(&mut self, replica: usize, hash: u32) {
        let digest = self.add(self.replicas[replica], hash);
        self.replicas[replica] = digest;
    }

    pub fn renew_lease(&mut self) {
        self.lease = true;
    }

    pub fn expire_lease(&mut self) {
        self.lease = false;
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// Takes the step, or refuses and changes nothing.
    pub fn truncate_hints(&mut self) -> Result<(), Refusal> {
        if self.hints == 0 {
            return Err(Refusal::NoHints);
        }
        if !self.lease {
            return Err(Refusal::NoLease);
        }
        if self.paused {
            return Err(Refusal::Paused);
        }
        if self.replicas.iter().any(|&d| d != self.primary) {
            return Err(Refusal::OutOfSync);
        }
        self.hints = 0;
        self.lease = false;
        Ok(())
    }

    pub fn primary_digest(&self) -> u32 {
        self.primary
    }

    pub fn replica_digest(&self, replica: usize) -> u32 {
        self.replicas[replica]
    }

    pub fn stored_hints(&self) -> usize {
        self.hints
    }

    pub fn has_lease(&self) -> bool {
        self.lease
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: usize = 4;
    const V: u32 = 8;
    const CAPACITY: usize = 2;

    /// The spec's `init`: `diff[r] = r + 1`.
    fn init() -> Store {
        let replicas: Vec<u32> = (0..=R as u32).map(|r| r + 1).collect();
        Store::new(V, CAPACITY, &replicas)
    }

    fn diff(s: &Store, r: usize) -> u32 {
        (s.replica_digest(r) + V - s.primary_digest()) % V
    }

    fn diffs(s: &Store) -> Vec<u32> {
        (0..=R).map(|r| diff(s, r)).collect()
    }

    /// Brings every replica in sync with the primary by delivering the missing hash.
    fn sync(s: &mut Store) {
        for r in 0..=R {
            let d = diff(s, r);
            if d != 0 {
                s.deliver(r, V - d);
            }
        }
        assert_eq!(diffs(s), vec![0; R + 1]);
    }

    /// The spec's state, computed directly from `hints.spock`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Model {
        diff: Vec<u32>,
        pending: usize,
        lease: bool,
        paused: bool,
    }

    fn spec_add(a: u32, b: u32) -> u32 {
        if a + b >= V { a + b - V } else { a + b }
    }

    fn observe(s: &Store) -> Model {
        Model { diff: diffs(s), pending: s.stored_hints(), lease: s.has_lease(), paused: s.is_paused() }
    }

    #[test]
    fn init_matches_spec() {
        let s = init();
        assert_eq!(s.primary_digest(), 0);
        assert_eq!(diffs(&s), vec![1, 2, 3, 4, 5]);
        assert_eq!(s.stored_hints(), 0);
        assert!(!s.has_lease());
        assert!(!s.is_paused());
    }

    #[test]
    fn new_reduces_digests_modulo() {
        let s = Store::new(V, CAPACITY, &[8, 9, 17]);
        assert_eq!((0..3).map(|r| s.replica_digest(r)).collect::<Vec<_>>(), vec![0, 1, 1]);
    }

    #[test]
    fn write_moves_only_lagging_diff() {
        let mut s = init();
        s.write(2, 3);
        assert_eq!(s.primary_digest(), 3);
        assert_eq!(diffs(&s), vec![1, 2, 0, 4, 5]);
        assert_eq!(s.stored_hints(), 1);
    }

    #[test]
    fn write_wraps_and_hash_v_is_identity_on_diff() {
        let mut s = init();
        s.write(0, 2); // diff 1 + (8 - 2) = 7
        assert_eq!(diff(&s, 0), 7);
        s.write(1, V); // add(diff, 0)
        assert_eq!(diffs(&s), vec![7, 2, 3, 4, 5]);
    }

    #[test]
    fn hints_are_capped_at_capacity() {
        let mut s = init();
        for _ in 0..5 {
            s.write(0, 1);
        }
        assert_eq!(s.stored_hints(), CAPACITY);
    }

    #[test]
    fn deliver_advances_one_replica() {
        let mut s = init();
        s.deliver(4, 3); // 5 + 3 = 8 -> 0
        assert_eq!(diffs(&s), vec![1, 2, 3, 4, 0]);
        assert_eq!(s.primary_digest(), 0);
        assert_eq!(s.stored_hints(), 0);
    }

    #[test]
    fn lease_and_pause_toggle() {
        let mut s = init();
        s.renew_lease();
        assert!(s.has_lease());
        s.expire_lease();
        assert!(!s.has_lease());
        s.pause();
        assert!(s.is_paused());
        s.resume();
        assert!(!s.is_paused());
    }

    #[test]
    fn refusals_follow_spec_order_and_change_nothing() {
        let mut s = init();
        s.pause();
        // Every require fails: the first one is named.
        let before = observe(&s);
        assert_eq!(s.truncate_hints(), Err(Refusal::NoHints));
        assert_eq!(observe(&s), before);

        s.write(0, 1);
        let before = observe(&s);
        assert_eq!(s.truncate_hints(), Err(Refusal::NoLease));
        assert_eq!(observe(&s), before);

        s.renew_lease();
        let before = observe(&s);
        assert_eq!(s.truncate_hints(), Err(Refusal::Paused));
        assert_eq!(observe(&s), before);

        s.resume();
        let before = observe(&s);
        assert_eq!(s.truncate_hints(), Err(Refusal::OutOfSync));
        assert_eq!(observe(&s), before);
    }

    #[test]
    fn out_of_sync_if_any_single_replica_lags() {
        for lagging in 0..=R {
            let mut s = init();
            s.write(lagging, 1);
            sync(&mut s);
            s.deliver(lagging, 1);
            s.renew_lease();
            assert_eq!(s.truncate_hints(), Err(Refusal::OutOfSync));
        }
    }

    #[test]
    fn truncate_clears_hints_and_lease() {
        let mut s = init();
        s.write(3, 5);
        s.write(1, 2);
        sync(&mut s);
        s.renew_lease();
        let primary = s.primary_digest();
        assert_eq!(s.truncate_hints(), Ok(()));
        assert_eq!(s.stored_hints(), 0);
        assert!(!s.has_lease());
        assert!(!s.is_paused());
        assert_eq!(s.primary_digest(), primary);
        assert_eq!(diffs(&s), vec![0; R + 1]);
        assert_eq!(s.truncate_hints(), Err(Refusal::NoHints));
    }

    /// Random walk checking every step against the spec's actions and the `bounded`
    /// invariant.
    #[test]
    fn random_walk_matches_spec() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let mut truncated = 0;
        for _ in 0..50 {
            let mut s = init();
            let mut m = observe(&s);
            for _ in 0..400 {
                let r = next(R as u64 + 1) as usize;
                let w = next(u64::from(V)) as u32 + 1;
                match next(9) {
                    0 | 1 => {
                        s.write(r, w);
                        m.diff[r] = spec_add(m.diff[r], V - w);
                        m.pending = if m.pending < 2 { m.pending + 1 } else { 2 };
                    }
                    2 => {
                        s.deliver(r, w);
                        m.diff[r] = spec_add(m.diff[r], w);
                    }
                    3 => {
                        // Read repair of every lagging replica, a sequence of spec
                        // `deliver` steps; syncs are otherwise a V^-R coincidence.
                        for r in 0..=R {
                            if m.diff[r] != 0 {
                                let w = V - m.diff[r];
                                s.deliver(r, w);
                                m.diff[r] = spec_add(m.diff[r], w);
                            }
                        }
                    }
                    4 => {
                        s.renew_lease();
                        m.lease = true;
                    }
                    5 => {
                        s.expire_lease();
                        m.lease = false;
                    }
                    6 => {
                        s.pause();
                        m.paused = true;
                    }
                    7 => {
                        s.resume();
                        m.paused = false;
                    }
                    _ => {
                        let enabled = m.pending > 0
                            && m.lease
                            && !m.paused
                            && m.diff.iter().all(|&d| d == 0);
                        let result = s.truncate_hints();
                        assert_eq!(result.is_ok(), enabled);
                        if enabled {
                            truncated += 1;
                            m.pending = 0;
                            m.lease = false;
                        }
                    }
                }
                assert_eq!(observe(&s), m);
                assert!(m.diff.iter().all(|&d| d < V), "bounded");
                assert!(s.primary_digest() < V);
            }
        }
        assert!(truncated > 0, "walk never reached truncate_hints");
    }
}
