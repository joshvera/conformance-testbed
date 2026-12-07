//! Hinted handoff with anti-entropy: implements `specs/sweep/sweep.spock`.
//!
//! A primary and its replicas each keep a digest of the writes they have applied, a
//! commutative hash modulo `modulus`. The spec models a replica by its difference from
//! the primary, `diff[r] = (replica_digest(r) - primary_digest()) mod modulus`; this
//! implementation keeps the absolute digests and derives that difference.

#[derive(Clone, Debug)]
pub struct Store {
    modulus: u32,
    capacity: usize,
    epochs: u32,
    primary: u32,
    replicas: Vec<u32>,
    hints: usize,
    epoch: u32,
    lease: bool,
    paused: bool,
}

impl Store {
    /// A primary with digest 0, one replica per entry of `replicas` (its digest), no
    /// stored hints, epoch 0, no lease, not paused.
    ///
    /// Panics if `modulus` is 0.
    pub fn new(modulus: u32, capacity: usize, epochs: u32, replicas: &[u32]) -> Store {
        assert!(modulus > 0, "modulus must be positive");
        Store {
            modulus,
            capacity,
            epochs,
            primary: 0,
            replicas: replicas.iter().map(|&d| d % modulus).collect(),
            hints: 0,
            epoch: 0,
            lease: false,
            paused: false,
        }
    }

    /// `(a + b) mod modulus`, without overflow.
    fn add(&self, a: u32, b: u32) -> u32 {
        ((u64::from(a) + u64::from(b)) % u64::from(self.modulus)) as u32
    }

    /// A write with hash `hash` reaches the primary and every replica but `lagging`,
    /// which falls behind; a hint is stored for it, up to `capacity`.
    pub fn write(&mut self, lagging: usize, hash: u32) {
        assert!(lagging < self.replicas.len(), "replica {lagging} out of range");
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

    /// Replica `replica` applies a write with hash `hash`.
    pub fn deliver(&mut self, replica: usize, hash: u32) {
        self.replicas[replica] = self.add(self.replicas[replica], hash);
    }

    /// The coordinator's hint sweep: when every replica is in sync, the lease is held
    /// and maintenance is not paused, drops the stored hints and advances the epoch
    /// (modulo `epochs`). Otherwise changes nothing.
    pub fn sweep(&mut self) {
        let in_sync = self.replicas.iter().all(|&d| d == self.primary);
        if in_sync && self.lease && !self.paused {
            self.hints = 0;
            self.epoch = if self.epoch.saturating_add(1) < self.epochs {
                self.epoch + 1
            } else {
                0
            };
        }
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

    pub fn primary_digest(&self) -> u32 {
        self.primary
    }

    pub fn replica_digest(&self, replica: usize) -> u32 {
        self.replicas[replica]
    }

    pub fn stored_hints(&self) -> usize {
        self.hints
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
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
    const EPOCHS: u32 = 2;
    const CAPACITY: usize = 2;

    /// The spec state of model `small`, transcribed literally.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Spec {
        diff: Vec<u32>,
        pending: usize,
        lease: bool,
        paused: bool,
        epoch: u32,
    }

    fn spec_add(a: u32, b: u32) -> u32 {
        if a + b >= V {
            a + b - V
        } else {
            a + b
        }
    }

    impl Spec {
        fn init() -> Spec {
            Spec {
                diff: (0..R as u32).map(|r| r + 1).collect(),
                pending: 0,
                lease: false,
                paused: false,
                epoch: 0,
            }
        }

        fn write(&mut self, r: usize, w: u32) {
            self.diff[r] = spec_add(self.diff[r], V - w);
            self.pending = if self.pending < 2 { self.pending + 1 } else { 2 };
        }

        fn deliver(&mut self, r: usize, w: u32) {
            self.diff[r] = spec_add(self.diff[r], w);
        }

        fn sweep(&mut self) {
            if self.diff.iter().all(|&d| d == 0) && self.lease && !self.paused {
                self.pending = 0;
                self.epoch = if self.epoch + 1 < EPOCHS { self.epoch + 1 } else { 0 };
            }
        }

        fn bounded(&self) -> bool {
            self.diff.iter().all(|&d| d < V)
        }
    }

    fn store() -> Store {
        let replicas: Vec<u32> = (0..R as u32).map(|r| r + 1).collect();
        Store::new(V, CAPACITY, EPOCHS, &replicas)
    }

    /// The abstraction function of API.md.
    fn abstraction(s: &Store) -> Spec {
        let p = s.primary_digest();
        Spec {
            diff: (0..R).map(|r| (s.replica_digest(r) + V - p) % V).collect(),
            pending: s.stored_hints(),
            lease: s.has_lease(),
            paused: s.is_paused(),
            epoch: s.epoch(),
        }
    }

    /// Brings every replica in sync with the primary through `deliver`.
    fn sync(s: &mut Store) {
        for r in 0..R {
            let d = (s.replica_digest(r) + V - s.primary_digest()) % V;
            if d != 0 {
                s.deliver(r, V - d);
            }
        }
    }

    #[test]
    fn init_matches_spec() {
        let s = store();
        assert_eq!(s.primary_digest(), 0);
        assert_eq!(abstraction(&s), Spec::init());
    }

    #[test]
    fn new_reduces_digests() {
        let s = Store::new(V, CAPACITY, EPOCHS, &[V + 3]);
        assert_eq!(s.replica_digest(0), 3);
    }

    #[test]
    fn write_lags_one_replica_and_caps_hints() {
        let mut s = store();
        let before: Vec<u32> = (0..R).map(|r| s.replica_digest(r)).collect();
        s.write(2, 5);
        assert_eq!(s.primary_digest(), 5);
        for r in 0..R {
            let expected = if r == 2 { before[r] } else { (before[r] + 5) % V };
            assert_eq!(s.replica_digest(r), expected);
        }
        assert_eq!(s.stored_hints(), 1);
        s.write(0, 1);
        s.write(0, 1);
        assert_eq!(s.stored_hints(), CAPACITY);
    }

    #[test]
    fn deliver_repairs_lagging_replica() {
        let mut s = store();
        sync(&mut s);
        s.write(1, 3);
        assert_eq!(abstraction(&s).diff[1], V - 3);
        s.deliver(1, 3);
        assert!(abstraction(&s).diff.iter().all(|&d| d == 0));
    }

    #[test]
    fn sweep_requires_sync_lease_and_not_paused() {
        let mut s = store();
        s.write(0, 1);
        s.renew_lease();
        // Out of sync: no change.
        s.sweep();
        assert_eq!(s.stored_hints(), 1);
        assert_eq!(s.epoch(), 0);

        sync(&mut s);
        s.expire_lease();
        s.sweep();
        assert_eq!((s.stored_hints(), s.epoch()), (1, 0));

        s.renew_lease();
        s.pause();
        s.sweep();
        assert_eq!((s.stored_hints(), s.epoch()), (1, 0));

        s.resume();
        s.sweep();
        assert_eq!((s.stored_hints(), s.epoch()), (0, 1));
    }

    #[test]
    fn sweep_advances_epoch_without_pending_hints_and_wraps() {
        // Per the spec action, the sweep does not require pending hints.
        let mut s = store();
        sync(&mut s);
        s.renew_lease();
        s.sweep();
        assert_eq!(s.epoch(), 1);
        s.sweep();
        assert_eq!(s.epoch(), 0);
    }

    #[test]
    fn lease_and_pause_toggle() {
        let mut s = store();
        s.renew_lease();
        assert!(s.has_lease());
        s.expire_lease();
        assert!(!s.has_lease());
        s.pause();
        assert!(s.is_paused());
        s.resume();
        assert!(!s.is_paused());
    }

    /// Random walks over `next`, checking the abstraction against the spec after every
    /// step, and the `bounded` invariant.
    #[test]
    fn random_walks_refine_spec() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut swept = false;
        for _ in 0..200 {
            let mut s = store();
            let mut spec = Spec::init();
            for _ in 0..200 {
                match next(7) {
                    0 => {
                        let (r, w) = (next(R as u64) as usize, 1 + next(V as u64) as u32);
                        s.write(r, w);
                        spec.write(r, w);
                    }
                    1 => {
                        // Bias delivery towards the repairing value so syncs occur.
                        let r = next(R as u64) as usize;
                        let w = if next(2) == 0 {
                            let d = spec.diff[r];
                            if d == 0 { 1 + next(V as u64 - 1) as u32 } else { V - d }
                        } else {
                            1 + next(V as u64 - 1) as u32
                        };
                        s.deliver(r, w);
                        spec.deliver(r, w);
                    }
                    2 => {
                        let before = spec.epoch;
                        s.sweep();
                        spec.sweep();
                        swept |= spec.epoch != before;
                    }
                    3 => {
                        s.renew_lease();
                        spec.lease = true;
                    }
                    4 => {
                        s.expire_lease();
                        spec.lease = false;
                    }
                    5 => {
                        s.pause();
                        spec.paused = true;
                    }
                    _ => {
                        s.resume();
                        spec.paused = false;
                    }
                }
                assert_eq!(abstraction(&s), spec);
                assert!(spec.bounded());
            }
        }
        assert!(swept, "walks never reached a successful sweep");
    }
}
