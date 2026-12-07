//! Stable checkpoints, as in PBFT. Implements `specs/ckpt/ckpt.spock`.
//!
//! Each replica reports the hash of its state at the current checkpoint. The primary makes
//! the checkpoint stable when every report agrees, the agreed hash is not the empty state's
//! (0), the log holds at least `window` entries, and no view change is under way. Making it
//! stable truncates the log and resets every report to the empty hash.

/// The checkpoint state: per-replica reports, log length and view-change flag.
#[derive(Clone, Debug)]
pub struct Checkpoints {
    reports: Vec<u32>,
    log: u32,
    log_cap: u32,
    window: u32,
    view_change: bool,
}

/// The `require` of `stabilize` that failed, in the spec's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Disagree,
    EmptyHash,
    ShortLog,
    ViewChange,
}

impl Checkpoints {
    /// `reports[r]` is replica r's report; log 0, no view change.
    ///
    /// # Panics
    /// If `reports` is empty: the spec always has replica 0.
    pub fn new(reports: &[u32], log_cap: u32, window: u32) -> Checkpoints {
        assert!(!reports.is_empty(), "at least one replica is required");
        Checkpoints {
            reports: reports.to_vec(),
            log: 0,
            log_cap,
            window,
            view_change: false,
        }
    }

    /// Overwrites replica `replica`'s last report with `hash`.
    pub fn report(&mut self, replica: usize, hash: u32) {
        self.reports[replica] = hash;
    }

    /// Appends one entry to the log, capped at `log_cap`.
    pub fn execute(&mut self) {
        self.log = if self.log < self.log_cap { self.log + 1 } else { self.log_cap };
    }

    /// Drops one entry from the log, floored at 0.
    pub fn compact(&mut self) {
        self.log = self.log.saturating_sub(1);
    }

    /// Starts a view change.
    pub fn suspect(&mut self) {
        self.view_change = true;
    }

    /// Finishes a view change.
    pub fn install(&mut self) {
        self.view_change = false;
    }

    /// Takes the step, or refuses and changes nothing.
    pub fn stabilize(&mut self) -> Result<(), Refusal> {
        let first = self.reports[0];
        if self.reports.iter().any(|&h| h != first) {
            return Err(Refusal::Disagree);
        }
        if first == 0 {
            return Err(Refusal::EmptyHash);
        }
        if self.log < self.window {
            return Err(Refusal::ShortLog);
        }
        if self.view_change {
            return Err(Refusal::ViewChange);
        }
        self.log = 0;
        self.reports.iter_mut().for_each(|h| *h = 0);
        Ok(())
    }

    pub fn report_of(&self, replica: usize) -> u32 {
        self.reports[replica]
    }

    pub fn log_len(&self) -> u32 {
        self.log
    }

    pub fn in_view_change(&self) -> bool {
        self.view_change
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Model `small`.
    const R: usize = 5;
    const LOG: u32 = 3;
    const WINDOW: u32 = 2;

    fn spec_init() -> Checkpoints {
        let reports: Vec<u32> = (0..R as u32).collect();
        Checkpoints::new(&reports, LOG, WINDOW)
    }

    fn agreed(hash: u32, log: u32) -> Checkpoints {
        let mut c = Checkpoints::new(&[hash; R], LOG, WINDOW);
        for _ in 0..log {
            c.execute();
        }
        c
    }

    fn snapshot(c: &Checkpoints) -> (Vec<u32>, u32, bool) {
        ((0..R).map(|r| c.report_of(r)).collect(), c.log_len(), c.in_view_change())
    }

    #[test]
    fn new_matches_spec_init() {
        let c = spec_init();
        for r in 0..R {
            assert_eq!(c.report_of(r), r as u32);
        }
        assert_eq!(c.log_len(), 0);
        assert!(!c.in_view_change());
    }

    #[test]
    fn report_overwrites_only_that_replica() {
        let mut c = spec_init();
        c.report(2, 7);
        c.report(2, 4);
        assert_eq!(snapshot(&c).0, vec![0, 1, 4, 3, 4]);
    }

    #[test]
    fn execute_caps_at_log() {
        let mut c = spec_init();
        for expected in [1, 2, 3, 3, 3] {
            c.execute();
            assert_eq!(c.log_len(), expected);
        }
    }

    #[test]
    fn compact_floors_at_zero() {
        let mut c = agreed(1, 2);
        for expected in [1, 0, 0] {
            c.compact();
            assert_eq!(c.log_len(), expected);
        }
    }

    #[test]
    fn suspect_and_install_toggle_view_change() {
        let mut c = spec_init();
        c.suspect();
        assert!(c.in_view_change());
        c.suspect();
        assert!(c.in_view_change());
        c.install();
        assert!(!c.in_view_change());
        c.install();
        assert!(!c.in_view_change());
    }

    #[test]
    fn stabilize_succeeds_and_resets() {
        let mut c = agreed(5, WINDOW);
        assert_eq!(c.stabilize(), Ok(()));
        assert_eq!(snapshot(&c), (vec![0; R], 0, false));
    }

    #[test]
    fn stabilize_at_full_log() {
        let mut c = agreed(8, LOG);
        assert_eq!(c.stabilize(), Ok(()));
        assert_eq!(c.log_len(), 0);
    }

    fn assert_refused(mut c: Checkpoints, why: Refusal) {
        let before = snapshot(&c);
        assert_eq!(c.stabilize(), Err(why));
        assert_eq!(snapshot(&c), before, "a refusal changes nothing");
    }

    #[test]
    fn refuses_disagreement() {
        // Any single dissenting replica, including replica 0, breaks agreement.
        for r in 0..R {
            let mut c = agreed(3, WINDOW);
            c.report(r, 4);
            assert_refused(c, Refusal::Disagree);
        }
    }

    #[test]
    fn refuses_empty_hash() {
        assert_refused(agreed(0, WINDOW), Refusal::EmptyHash);
    }

    #[test]
    fn refuses_short_log() {
        assert_refused(agreed(3, WINDOW - 1), Refusal::ShortLog);
    }

    #[test]
    fn refuses_view_change() {
        let mut c = agreed(3, WINDOW);
        c.suspect();
        assert_refused(c, Refusal::ViewChange);
    }

    #[test]
    fn refusals_follow_spec_order() {
        // Every require fails: the first one is named.
        let mut c = spec_init();
        c.suspect();
        assert_refused(c.clone(), Refusal::Disagree);
        // Agree on the empty hash with a short log and a view change.
        for r in 0..R {
            c.report(r, 0);
        }
        assert_refused(c.clone(), Refusal::EmptyHash);
        for r in 0..R {
            c.report(r, 6);
        }
        assert_refused(c.clone(), Refusal::ShortLog);
        c.execute();
        c.execute();
        assert_refused(c.clone(), Refusal::ViewChange);
        c.install();
        assert_eq!(c.stabilize(), Ok(()));
    }

    #[test]
    fn stabilize_twice_refuses_empty_hash() {
        let mut c = agreed(2, WINDOW);
        assert_eq!(c.stabilize(), Ok(()));
        assert_eq!(c.stabilize(), Err(Refusal::EmptyHash));
    }

    #[test]
    fn single_replica_agrees_with_itself() {
        let mut c = Checkpoints::new(&[1], LOG, WINDOW);
        c.execute();
        c.execute();
        assert_eq!(c.stabilize(), Ok(()));
        assert_eq!(c.report_of(0), 0);
    }

    #[test]
    fn bounded_invariant_holds_on_walk() {
        // Deterministic pseudo-random walk over all actions; log stays in 0..=LOG.
        let mut c = spec_init();
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..10_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            match seed % 6 {
                0 => c.report((seed >> 8) as usize % R, (seed >> 16) as u32 % 9),
                1 => c.execute(),
                2 => c.compact(),
                3 => c.suspect(),
                4 => c.install(),
                _ => {
                    let _ = c.stabilize();
                }
            }
            assert!(c.log_len() <= LOG);
        }
    }

    #[test]
    #[should_panic]
    fn new_rejects_no_replicas() {
        Checkpoints::new(&[], LOG, WINDOW);
    }
}
