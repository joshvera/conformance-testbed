//! Hinted handoff with anti-entropy, after Dynamo and Cassandra. A coordinator writes to a
//! primary and a set of replicas; when a write misses a replica it stores a hint naming
//! that replica and the write's hash. Each node keeps a digest of the writes it has applied,
//! a commutative hash (the sum of write hashes modulo `modulus`), standing in for a Merkle
//! root. The coordinator may truncate its hints only when they are provably redundant
//! (every replica's digest equals the primary's), it holds its lease, and maintenance is not
//! paused. Truncation gives up the lease. Single-threaded and sans-IO.

/// Why `truncate_hints` was refused. A refused truncation changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No hints are stored.
    NoHints,
    /// The coordinator does not hold its lease.
    NoLease,
    /// Maintenance is paused.
    Paused,
    /// Some replica's digest differs from the primary's.
    OutOfSync,
}

/// A commutative digest: the sum of applied write hashes modulo the store's modulus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Digest(u32);

impl Digest {
    fn apply(self, hash: u32, modulus: u32) -> Digest {
        let sum = (u64::from(self.0) + u64::from(hash)) % u64::from(modulus);
        Digest(u32::try_from(sum).expect("a value below a u32 modulus fits in u32"))
    }
}

/// A write a replica missed, kept for later handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hint {
    replica: usize,
    hash: u32,
}

#[derive(Clone, Debug)]
pub struct Store {
    modulus: u32,
    capacity: usize,
    primary: Digest,
    replicas: Vec<Digest>,
    hints: Vec<Hint>,
    lease: bool,
    paused: bool,
}

impl Store {
    /// A primary with digest 0 and one replica per entry of `replicas` (its digest), no
    /// stored hints, no lease, not paused. The hint store holds at most `capacity` hints.
    pub fn new(modulus: u32, capacity: usize, replicas: &[u32]) -> Store {
        assert!(modulus > 0, "the digest modulus must be positive");
        Store {
            modulus,
            capacity,
            primary: Digest(0),
            replicas: replicas.iter().map(|&d| Digest(d % modulus)).collect(),
            hints: Vec::with_capacity(capacity),
            lease: false,
            paused: false,
        }
    }

    /// A write with hash `hash` reaches the primary and every replica except `lagging`;
    /// a hint for `lagging` is stored unless the hint store is full.
    pub fn write(&mut self, lagging: usize, hash: u32) {
        self.check_replica(lagging);
        let modulus = self.modulus;
        self.primary = self.primary.apply(hash, modulus);
        for (r, digest) in self.replicas.iter_mut().enumerate() {
            if r != lagging {
                *digest = digest.apply(hash, modulus);
            }
        }
        if self.hints.len() < self.capacity {
            self.hints.push(Hint {
                replica: lagging,
                hash,
            });
        }
    }

    /// Replica `replica` applies a write with hash `hash` (a read repair or a stray write).
    /// Stored hints are unchanged.
    pub fn deliver(&mut self, replica: usize, hash: u32) {
        self.check_replica(replica);
        self.replicas[replica] = self.replicas[replica].apply(hash, self.modulus);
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

    /// Drops every stored hint and gives up the lease, or refuses and changes nothing.
    /// Preconditions are checked in order: hints pending, lease held, not paused, every
    /// replica in sync with the primary.
    pub fn truncate_hints(&mut self) -> Result<(), Refusal> {
        if self.hints.is_empty() {
            return Err(Refusal::NoHints);
        }
        if !self.lease {
            return Err(Refusal::NoLease);
        }
        if self.paused {
            return Err(Refusal::Paused);
        }
        if !self.in_sync() {
            return Err(Refusal::OutOfSync);
        }
        self.hints.clear();
        self.lease = false;
        Ok(())
    }

    pub fn primary_digest(&self) -> u32 {
        self.primary.0
    }

    pub fn replica_digest(&self, replica: usize) -> u32 {
        self.check_replica(replica);
        self.replicas[replica].0
    }

    pub fn stored_hints(&self) -> usize {
        self.hints.len()
    }

    pub fn has_lease(&self) -> bool {
        self.lease
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Whether every replica's digest equals the primary's.
    fn in_sync(&self) -> bool {
        self.replicas.iter().all(|&d| d == self.primary)
    }

    fn check_replica(&self, replica: usize) {
        assert!(
            replica < self.replicas.len(),
            "replica {replica} out of range (0..{})",
            self.replicas.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model's `diff[r]`: the replica's digest minus the primary's, modulo `modulus`.
    fn diff(s: &Store, r: usize, modulus: u32) -> u32 {
        (s.replica_digest(r) + modulus - s.primary_digest()) % modulus
    }

    /// The `small` model's initial state: R = 4, V = 8, diff[r] = r + 1, capacity 2.
    fn small() -> Store {
        Store::new(8, 2, &[1, 2, 3, 4])
    }

    /// Four replicas already in sync with the primary.
    fn synced() -> Store {
        Store::new(8, 2, &[0, 0, 0, 0])
    }

    #[test]
    fn new_store_is_idle() {
        let s = small();
        assert_eq!(s.primary_digest(), 0);
        assert_eq!((0..4).map(|r| s.replica_digest(r)).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(s.stored_hints(), 0);
        assert!(!s.has_lease());
        assert!(!s.is_paused());
    }

    #[test]
    fn write_lags_one_replica_and_stores_a_hint() {
        let mut s = small();
        s.write(2, 3);
        assert_eq!(s.primary_digest(), 3);
        assert_eq!(diff(&s, 0, 8), 1);
        assert_eq!(diff(&s, 1, 8), 2);
        assert_eq!(diff(&s, 2, 8), 0);
        assert_eq!(diff(&s, 3, 8), 4);
        assert_eq!(s.stored_hints(), 1);
    }

    #[test]
    fn digests_wrap_modulo() {
        let mut s = small();
        s.write(0, 7);
        s.write(1, 7);
        assert_eq!(s.primary_digest(), 6);
        assert_eq!(s.replica_digest(3), 2);
        assert_eq!(diff(&s, 0, 8), 2);
    }

    #[test]
    fn hint_store_is_capped() {
        let mut s = small();
        for _ in 0..5 {
            s.write(0, 1);
        }
        assert_eq!(s.stored_hints(), 2);
        assert_eq!(s.primary_digest(), 5);
    }

    #[test]
    fn deliver_moves_one_replica_and_keeps_hints() {
        let mut s = small();
        s.write(1, 5);
        s.deliver(1, 5);
        assert_eq!(diff(&s, 1, 8), 2);
        assert_eq!(s.stored_hints(), 1);
        s.deliver(3, 4);
        assert_eq!(diff(&s, 3, 8), 0);
        assert_eq!(s.primary_digest(), 5);
    }

    #[test]
    fn lease_and_pause_toggle() {
        let mut s = small();
        s.renew_lease();
        s.pause();
        assert!(s.has_lease() && s.is_paused());
        s.expire_lease();
        s.resume();
        assert!(!s.has_lease() && !s.is_paused());
    }

    #[test]
    fn truncate_drops_hints_and_gives_up_lease() {
        let mut s = synced();
        s.write(2, 3);
        s.deliver(2, 3);
        s.renew_lease();
        assert_eq!(s.truncate_hints(), Ok(()));
        assert_eq!(s.stored_hints(), 0);
        assert!(!s.has_lease());
        assert!(!s.is_paused());
        assert_eq!(s.primary_digest(), 3);
        assert!((0..4).all(|r| s.replica_digest(r) == 3));
    }

    /// Asserts a refusal and that the observable state is unchanged.
    fn assert_refused(s: &mut Store, want: Refusal) {
        let before = format!("{s:?}");
        assert_eq!(s.truncate_hints(), Err(want));
        assert_eq!(format!("{s:?}"), before);
    }

    #[test]
    fn truncate_refuses_without_hints() {
        let mut s = synced();
        s.renew_lease();
        assert_refused(&mut s, Refusal::NoHints);
    }

    #[test]
    fn truncate_refuses_without_lease() {
        let mut s = synced();
        s.write(0, 1);
        s.deliver(0, 1);
        assert_refused(&mut s, Refusal::NoLease);
    }

    #[test]
    fn truncate_refuses_when_paused() {
        let mut s = synced();
        s.write(0, 1);
        s.deliver(0, 1);
        s.renew_lease();
        s.pause();
        assert_refused(&mut s, Refusal::Paused);
        s.resume();
        assert_eq!(s.truncate_hints(), Ok(()));
    }

    #[test]
    fn truncate_refuses_when_out_of_sync() {
        let mut s = synced();
        s.write(0, 1);
        s.renew_lease();
        assert_refused(&mut s, Refusal::OutOfSync);
    }

    #[test]
    fn truncate_reports_first_failing_precondition() {
        // Every precondition fails: no hints is reported.
        let mut s = small();
        s.pause();
        assert_refused(&mut s, Refusal::NoHints);
        // Hints pending, no lease, paused, out of sync: no lease is reported.
        s.write(0, 1);
        assert_refused(&mut s, Refusal::NoLease);
        // With the lease, paused wins over out of sync.
        s.renew_lease();
        assert_refused(&mut s, Refusal::Paused);
        s.resume();
        assert_refused(&mut s, Refusal::OutOfSync);
    }

    #[test]
    fn sync_by_coincidence_allows_truncation() {
        // Replicas reach the primary's digest through stray writes, not the hinted ones.
        let mut s = small();
        s.write(0, 2);
        s.renew_lease();
        // diff = [7, 2, 3, 4]; bring each to 0.
        s.deliver(0, 1);
        s.deliver(1, 6);
        s.deliver(2, 5);
        s.deliver(3, 4);
        assert!((0..4).all(|r| diff(&s, r, 8) == 0));
        assert_eq!(s.truncate_hints(), Ok(()));
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn unknown_replica_panics() {
        small().deliver(4, 1);
    }
}
