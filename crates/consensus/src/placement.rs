//! Shard placement with a rebalance commit.
//!
//! Implements `specs/placement/placement.spock`, model `small` (K 6, GENS 2). Shard `s` sits
//! on node `node_of(s)`; the map is a permutation of `0..K`. `rebalance` commits only when
//! every shard is on its preferred node (node = shard), no move is in flight, the system is
//! not draining, and at least 2 credits remain.

/// Cap on moves in flight (`begin_move` saturates here).
const MAX_INFLIGHT: u32 = 2;
/// Cap on credits (`refill` saturates here).
const MAX_CREDITS: u32 = 3;
/// Credits spent by one `rebalance`.
const REBALANCE_COST: u32 = 2;

/// The first `require` of `rebalance` that fails, in the spec's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unbalanced,
    MovesInFlight,
    Draining,
    NoCredits,
}

#[derive(Clone, Debug)]
pub struct Placement {
    place: Vec<u32>,
    inflight: u32,
    draining: bool,
    credits: u32,
    generation: u32,
    gens: u32,
}

impl Placement {
    /// `nodes[s]` is shard s's node (a permutation of 0..nodes.len()); no moves in flight,
    /// not draining, 0 credits, generation 0. `gens` is GENS.
    ///
    /// Panics if `nodes` is not a permutation of `0..nodes.len()`.
    pub fn new(nodes: &[u32], gens: u32) -> Placement {
        let mut seen = vec![false; nodes.len()];
        for &n in nodes {
            let slot = seen
                .get_mut(n as usize)
                .unwrap_or_else(|| panic!("node {n} out of range 0..{}", nodes.len()));
            assert!(!*slot, "node {n} assigned to more than one shard");
            *slot = true;
        }
        Placement {
            place: nodes.to_vec(),
            inflight: 0,
            draining: false,
            credits: 0,
            generation: 0,
            gens,
        }
    }

    /// Swaps the nodes of shards `i` and `j`. Panics if either is out of range.
    pub fn migrate(&mut self, i: usize, j: usize) {
        self.place.swap(i, j);
    }

    pub fn begin_move(&mut self) {
        self.inflight = (self.inflight + 1).min(MAX_INFLIGHT);
    }

    pub fn end_move(&mut self) {
        self.inflight = self.inflight.saturating_sub(1);
    }

    pub fn drain(&mut self) {
        self.draining = true;
    }

    pub fn undrain(&mut self) {
        self.draining = false;
    }

    pub fn refill(&mut self) {
        self.credits = (self.credits + 1).min(MAX_CREDITS);
    }

    pub fn charge(&mut self) {
        self.credits = self.credits.saturating_sub(1);
    }

    /// Takes the step, or refuses and changes nothing.
    pub fn rebalance(&mut self) -> Result<(), Refusal> {
        if !self.place.iter().enumerate().all(|(s, &n)| n as usize == s) {
            return Err(Refusal::Unbalanced);
        }
        if self.inflight != 0 {
            return Err(Refusal::MovesInFlight);
        }
        if self.draining {
            return Err(Refusal::Draining);
        }
        if self.credits < REBALANCE_COST {
            return Err(Refusal::NoCredits);
        }
        self.credits -= REBALANCE_COST;
        self.generation = if self.generation + 1 < self.gens { self.generation + 1 } else { 0 };
        Ok(())
    }

    pub fn node_of(&self, shard: usize) -> u32 {
        self.place[shard]
    }

    pub fn moves_in_flight(&self) -> u32 {
        self.inflight
    }

    pub fn is_draining(&self) -> bool {
        self.draining
    }

    pub fn credits(&self) -> u32 {
        self.credits
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: usize = 6;
    const GENS: u32 = 2;

    /// The spec's `init`: shard s on node (s + 1) mod K.
    fn spec_init() -> Placement {
        let nodes: Vec<u32> = (0..K).map(|s| ((s + 1) % K) as u32).collect();
        Placement::new(&nodes, GENS)
    }

    fn balanced() -> Placement {
        let nodes: Vec<u32> = (0..K as u32).collect();
        Placement::new(&nodes, GENS)
    }

    fn snapshot(p: &Placement) -> (Vec<u32>, u32, bool, u32, u32) {
        (
            (0..K).map(|s| p.node_of(s)).collect(),
            p.moves_in_flight(),
            p.is_draining(),
            p.credits(),
            p.generation(),
        )
    }

    fn is_permutation(p: &Placement) -> bool {
        (0..K as u32).all(|n| (0..K).any(|s| p.node_of(s) == n))
    }

    /// Rotates the spec's initial layout back to node = shard with K - 1 swaps.
    fn sort_layout(p: &mut Placement) {
        for s in 0..K {
            let at = (0..K).find(|&t| p.node_of(t) == s as u32).unwrap();
            p.migrate(s, at);
        }
    }

    #[test]
    fn new_sets_initial_state() {
        let p = spec_init();
        assert_eq!(
            snapshot(&p),
            (vec![1, 2, 3, 4, 5, 0], 0, false, 0, 0)
        );
        assert!(is_permutation(&p));
    }

    #[test]
    #[should_panic]
    fn new_rejects_duplicate_node() {
        Placement::new(&[0, 0, 1], GENS);
    }

    #[test]
    #[should_panic]
    fn new_rejects_out_of_range_node() {
        Placement::new(&[0, 3, 1], GENS);
    }

    #[test]
    fn migrate_swaps_and_preserves_permutation() {
        let mut p = spec_init();
        p.migrate(0, 5);
        assert_eq!(p.node_of(0), 0);
        assert_eq!(p.node_of(5), 1);
        assert!(is_permutation(&p));
        let before = snapshot(&p);
        p.migrate(3, 3);
        assert_eq!(snapshot(&p), before);
    }

    #[test]
    fn migrate_touches_only_place() {
        let mut p = spec_init();
        p.begin_move();
        p.drain();
        p.refill();
        p.migrate(1, 2);
        assert_eq!(snapshot(&p), (vec![1, 3, 2, 4, 5, 0], 1, true, 1, 0));
    }

    #[test]
    fn inflight_saturates_at_bounds() {
        let mut p = spec_init();
        p.end_move();
        assert_eq!(p.moves_in_flight(), 0);
        for expected in [1, 2, 2] {
            p.begin_move();
            assert_eq!(p.moves_in_flight(), expected);
        }
        for expected in [1, 0, 0] {
            p.end_move();
            assert_eq!(p.moves_in_flight(), expected);
        }
    }

    #[test]
    fn credits_saturate_at_bounds() {
        let mut p = spec_init();
        p.charge();
        assert_eq!(p.credits(), 0);
        for expected in [1, 2, 3, 3] {
            p.refill();
            assert_eq!(p.credits(), expected);
        }
        for expected in [2, 1, 0, 0] {
            p.charge();
            assert_eq!(p.credits(), expected);
        }
    }

    #[test]
    fn drain_and_undrain_are_idempotent() {
        let mut p = spec_init();
        p.drain();
        p.drain();
        assert!(p.is_draining());
        p.undrain();
        p.undrain();
        assert!(!p.is_draining());
    }

    #[test]
    fn rebalance_refuses_unbalanced_first() {
        // Every require fails; the first one is reported.
        let mut p = spec_init();
        p.begin_move();
        p.drain();
        let before = snapshot(&p);
        assert_eq!(p.rebalance(), Err(Refusal::Unbalanced));
        assert_eq!(snapshot(&p), before);
    }

    #[test]
    fn rebalance_refusal_order() {
        let mut p = balanced();
        p.begin_move();
        p.drain();
        let before = snapshot(&p);
        assert_eq!(p.rebalance(), Err(Refusal::MovesInFlight));
        assert_eq!(snapshot(&p), before);

        p.end_move();
        let before = snapshot(&p);
        assert_eq!(p.rebalance(), Err(Refusal::Draining));
        assert_eq!(snapshot(&p), before);

        p.undrain();
        p.refill();
        let before = snapshot(&p);
        assert_eq!(p.rebalance(), Err(Refusal::NoCredits));
        assert_eq!(snapshot(&p), before);

        p.refill();
        assert_eq!(p.rebalance(), Ok(()));
    }

    #[test]
    fn rebalance_spends_credits_and_wraps_generation() {
        let mut p = balanced();
        p.refill();
        p.refill();
        p.refill();
        assert_eq!(p.rebalance(), Ok(()));
        assert_eq!(snapshot(&p), (vec![0, 1, 2, 3, 4, 5], 0, false, 1, 1));
        p.refill();
        assert_eq!(p.rebalance(), Ok(()));
        assert_eq!(p.credits(), 0);
        assert_eq!(p.generation(), 0, "generation wraps modulo GENS");
    }

    #[test]
    fn generation_with_more_gens() {
        let mut p = Placement::new(&[0, 1, 2], 3);
        for expected in [1, 2, 0, 1] {
            p.refill();
            p.refill();
            assert_eq!(p.rebalance(), Ok(()));
            assert_eq!(p.generation(), expected);
        }
    }

    #[test]
    fn reaches_rebalance_from_spec_init() {
        let mut p = spec_init();
        p.refill();
        p.refill();
        assert_eq!(p.rebalance(), Err(Refusal::Unbalanced));
        sort_layout(&mut p);
        assert!(is_permutation(&p));
        assert_eq!(p.rebalance(), Ok(()));
        assert_eq!(snapshot(&p), (vec![0, 1, 2, 3, 4, 5], 0, false, 0, 1));
    }

    #[test]
    fn permutation_invariant_holds_under_swap_sequences() {
        // Deterministic pseudo-random walk over all actions; checks the model's invariant.
        let mut p = spec_init();
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..10_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            match x % 9 {
                0 => p.migrate((x >> 8) as usize % K, (x >> 16) as usize % K),
                1 => p.begin_move(),
                2 => p.end_move(),
                3 => p.drain(),
                4 => p.undrain(),
                5 => p.refill(),
                6 => p.charge(),
                _ => {
                    let before = snapshot(&p);
                    if p.rebalance().is_err() {
                        assert_eq!(snapshot(&p), before);
                    }
                }
            }
            assert!(is_permutation(&p));
            assert!(p.moves_in_flight() <= MAX_INFLIGHT);
            assert!(p.credits() <= MAX_CREDITS);
            assert!(p.generation() < GENS);
        }
    }
}
