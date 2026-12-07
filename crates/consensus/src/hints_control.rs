//! Hinted handoff with anti-entropy, written from `specs/hints/hints.spock`.
//!
//! A primary and its replicas each keep a digest of the writes they have applied: a
//! commutative hash modulo `modulus`, the abstraction of a Merkle root. A write that
//! misses a replica leaves a hint for it in a bounded store. The coordinator may drop the
//! stored hints only when every replica is in sync with the primary, it holds its lease,
//! and maintenance is not paused.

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

/// Why `truncate_hints` refused, checked in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoHints,
    NoLease,
    Paused,
    OutOfSync,
}

impl Store {
    /// A primary with digest 0 and one replica per entry of `replicas` (its digest), no
    /// stored hints, no lease, not paused. The hint store holds at most `capacity` hints.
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
        ((u64::from(digest) + u64::from(hash)) % u64::from(self.modulus)) as u32
    }

    /// A write with hash `hash` reaches the primary and every replica except `lagging`;
    /// a hint for `lagging` is stored unless the hint store is full.
    pub fn write(&mut self, lagging: usize, hash: u32) {
        assert!(lagging < self.replicas.len(), "no replica {lagging}");
        self.primary = self.add(self.primary, hash);
        for r in 0..self.replicas.len() {
            if r != lagging {
                self.replicas[r] = self.add(self.replicas[r], hash);
            }
        }
        if self.hints < self.capacity {
            self.hints += 1;
        }
    }

    /// Replica `replica` applies a write with hash `hash` (a read repair or a stray write).
    /// Stored hints are unchanged.
    pub fn deliver(&mut self, replica: usize, hash: u32) {
        self.replicas[replica] = self.add(self.replicas[replica], hash);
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

    /// The model's `diff[r]`.
    fn diff(s: &Store, r: usize) -> u32 {
        (s.replica_digest(r) + s.modulus - s.primary_digest()) % s.modulus
    }

    #[test]
    fn write_lags_one_replica_and_caps_hints() {
        let mut s = Store::new(8, 2, &[0, 0, 0]);
        s.write(1, 3);
        assert_eq!(s.primary_digest(), 3);
        assert_eq!((diff(&s, 0), diff(&s, 1), diff(&s, 2)), (0, 5, 0));
        s.write(1, 6);
        s.write(0, 7);
        assert_eq!(s.stored_hints(), 2);
        assert_eq!(s.primary_digest(), 0);
        for r in 0..3 {
            assert!(diff(&s, r) < 8);
        }
    }

    #[test]
    fn truncate_refuses_in_order_and_changes_nothing() {
        let mut s = Store::new(8, 2, &[0, 0]);
        assert_eq!(s.truncate_hints(), Err(Refusal::NoHints));
        s.write(0, 2);
        assert_eq!(s.truncate_hints(), Err(Refusal::NoLease));
        s.renew_lease();
        s.pause();
        assert_eq!(s.truncate_hints(), Err(Refusal::Paused));
        s.resume();
        assert_eq!(s.truncate_hints(), Err(Refusal::OutOfSync));
        assert_eq!(s.stored_hints(), 1);
        assert!(s.has_lease());
    }

    #[test]
    fn truncate_after_hint_delivered() {
        let mut s = Store::new(8, 2, &[0, 0]);
        s.write(0, 5);
        s.deliver(0, 5);
        assert_eq!(s.stored_hints(), 1);
        s.renew_lease();
        assert_eq!(s.truncate_hints(), Ok(()));
        assert_eq!(s.stored_hints(), 0);
        assert!(!s.has_lease());
        assert!(!s.is_paused());
    }

    #[test]
    fn initial_digests_follow_the_model() {
        let s = Store::new(8, 2, &[1, 2, 3, 4, 5]);
        assert_eq!(s.primary_digest(), 0);
        assert_eq!(diff(&s, 4), 5);
    }
}
