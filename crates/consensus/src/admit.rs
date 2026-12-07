//! Admission controller: a shared token bucket in front of per-backend circuit breakers.
//!
//! Implements `specs/admit/admit.spock`; the API is fixed by `specs/admit/API.md`.
//! Each action either takes the step or returns the `Refusal` naming the first failing
//! `require`, in the spec's order, and leaves the state unchanged.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoToken,
    NotClosed,
    NotHalfOpen,
    NoHedge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub bucket: u32,
    pub fails: u32,
    pub cool: u32,
    pub probes: u32,
}

const PRIMARY: usize = 0;
const SECONDARY: usize = 1;

/// One breaker. `count` is consecutive failures (closed), ticks (open), or consecutive
/// successes (half-open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Breaker {
    mode: Mode,
    count: u32,
}

impl Breaker {
    const CLOSED: Breaker = Breaker { mode: Mode::Closed, count: 0 };

    fn with(mode: Mode, count: u32) -> Breaker {
        Breaker { mode, count }
    }

    fn after_ok(self, limits: &Limits) -> Breaker {
        match self.mode {
            Mode::Closed => Breaker::CLOSED,
            Mode::HalfOpen if self.count + 1 == limits.probes => Breaker::CLOSED,
            Mode::HalfOpen => Breaker::with(Mode::HalfOpen, self.count + 1),
            Mode::Open => self,
        }
    }

    fn after_fail(self, limits: &Limits) -> Breaker {
        match self.mode {
            Mode::Closed if self.count + 1 == limits.fails => Breaker::with(Mode::Open, 0),
            Mode::Closed => Breaker::with(Mode::Closed, self.count + 1),
            Mode::HalfOpen => Breaker::with(Mode::Open, 0),
            Mode::Open => self,
        }
    }

    fn after_tick(self, limits: &Limits) -> Breaker {
        match self.mode {
            Mode::Open if self.count + 1 == limits.cool => Breaker::with(Mode::HalfOpen, 0),
            Mode::Open => Breaker::with(Mode::Open, self.count + 1),
            _ => self,
        }
    }
}

/// Which outcome a call had; selects `after_ok` or `after_fail`.
#[derive(Clone, Copy)]
enum Outcome {
    Ok,
    Fail,
}

#[derive(Clone, Debug)]
pub struct Admission {
    limits: Limits,
    tokens: u32,
    breakers: Vec<Breaker>,
}

impl Admission {
    /// A full bucket and `backends` closed breakers with count 0.
    pub fn new(limits: Limits, backends: usize) -> Admission {
        Admission { limits, tokens: limits.bucket, breakers: vec![Breaker::CLOSED; backends] }
    }

    pub fn tick(&mut self) {
        if self.tokens < self.limits.bucket {
            self.tokens += 1;
        }
        let limits = self.limits;
        for b in &mut self.breakers {
            *b = b.after_tick(&limits);
        }
    }

    /// Each takes the step, or refuses and changes nothing.
    ///
    /// # Panics
    /// The per-backend actions and accessors panic if `backend` is out of range.
    pub fn call_ok(&mut self, backend: usize) -> Result<(), Refusal> {
        self.call(backend, Mode::Closed, Refusal::NotClosed, Outcome::Ok)
    }

    pub fn call_fail(&mut self, backend: usize) -> Result<(), Refusal> {
        self.call(backend, Mode::Closed, Refusal::NotClosed, Outcome::Fail)
    }

    pub fn probe_ok(&mut self, backend: usize) -> Result<(), Refusal> {
        self.call(backend, Mode::HalfOpen, Refusal::NotHalfOpen, Outcome::Ok)
    }

    pub fn probe_fail(&mut self, backend: usize) -> Result<(), Refusal> {
        self.call(backend, Mode::HalfOpen, Refusal::NotHalfOpen, Outcome::Fail)
    }

    /// A primary call sent to the secondary, which succeeded there. Refused with `NoHedge`
    /// unless the primary is open and the secondary is closed or half-open (or if there is
    /// no secondary).
    pub fn hedge(&mut self) -> Result<(), Refusal> {
        self.require_token()?;
        let hedgeable = self.breakers.len() > SECONDARY
            && self.breakers[PRIMARY].mode == Mode::Open
            && matches!(self.breakers[SECONDARY].mode, Mode::Closed | Mode::HalfOpen);
        if !hedgeable {
            return Err(Refusal::NoHedge);
        }
        self.spend(SECONDARY, Outcome::Ok);
        Ok(())
    }

    pub fn tokens(&self) -> u32 {
        self.tokens
    }

    pub fn mode(&self, backend: usize) -> Mode {
        self.breakers[backend].mode
    }

    pub fn count(&self, backend: usize) -> u32 {
        self.breakers[backend].count
    }

    fn require_token(&self) -> Result<(), Refusal> {
        if self.tokens > 0 { Ok(()) } else { Err(Refusal::NoToken) }
    }

    fn call(
        &mut self,
        backend: usize,
        mode: Mode,
        refusal: Refusal,
        outcome: Outcome,
    ) -> Result<(), Refusal> {
        assert!(backend < self.breakers.len(), "backend {backend} out of range");
        self.require_token()?;
        if self.breakers[backend].mode != mode {
            return Err(refusal);
        }
        self.spend(backend, outcome);
        Ok(())
    }

    fn spend(&mut self, backend: usize, outcome: Outcome) {
        self.tokens -= 1;
        let b = self.breakers[backend];
        self.breakers[backend] = match outcome {
            Outcome::Ok => b.after_ok(&self.limits),
            Outcome::Fail => b.after_fail(&self.limits),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Model `deep`.
    const DEEP: Limits = Limits { bucket: 2, fails: 6, cool: 4, probes: 6 };

    fn deep() -> Admission {
        Admission::new(DEEP, 2)
    }

    fn snapshot(a: &Admission) -> (u32, Vec<(Mode, u32)>) {
        (a.tokens(), (0..2).map(|b| (a.mode(b), a.count(b))).collect())
    }

    /// Fails backend `b` until it opens, ticking to refill the bucket.
    fn open(a: &mut Admission, b: usize) {
        for _ in 0..DEEP.fails {
            if a.tokens() == 0 {
                a.tick();
            }
            a.call_fail(b).unwrap();
        }
        assert_eq!(a.mode(b), Mode::Open);
    }

    /// Ticks an open breaker on `b` until it goes half-open.
    fn cool(a: &mut Admission, b: usize) {
        for _ in 0..DEEP.cool {
            a.tick();
        }
        assert_eq!(a.mode(b), Mode::HalfOpen);
        assert_eq!(a.count(b), 0);
    }

    #[test]
    fn init_is_full_and_closed() {
        let a = deep();
        assert_eq!(snapshot(&a), (2, vec![(Mode::Closed, 0), (Mode::Closed, 0)]));
    }

    #[test]
    fn tick_caps_tokens_at_bucket() {
        let mut a = deep();
        a.tick();
        assert_eq!(a.tokens(), 2);
        a.call_ok(0).unwrap();
        a.tick();
        assert_eq!(a.tokens(), 2);
    }

    #[test]
    fn no_token_refuses_first_and_changes_nothing() {
        let mut a = deep();
        a.call_ok(0).unwrap();
        a.call_ok(1).unwrap();
        let before = snapshot(&a);
        assert_eq!(a.call_ok(0), Err(Refusal::NoToken));
        assert_eq!(a.call_fail(0), Err(Refusal::NoToken));
        // Token require precedes the mode require even when the mode is also wrong.
        assert_eq!(a.probe_ok(0), Err(Refusal::NoToken));
        assert_eq!(a.probe_fail(0), Err(Refusal::NoToken));
        assert_eq!(a.hedge(), Err(Refusal::NoToken));
        assert_eq!(snapshot(&a), before);
    }

    #[test]
    fn mode_refusals_change_nothing() {
        let mut a = deep();
        let before = snapshot(&a);
        assert_eq!(a.probe_ok(0), Err(Refusal::NotHalfOpen));
        assert_eq!(a.probe_fail(1), Err(Refusal::NotHalfOpen));
        assert_eq!(a.hedge(), Err(Refusal::NoHedge));
        assert_eq!(snapshot(&a), before);

        open(&mut a, 0);
        a.tick();
        let before = snapshot(&a);
        assert_eq!(a.call_ok(0), Err(Refusal::NotClosed));
        assert_eq!(a.call_fail(0), Err(Refusal::NotClosed));
        assert_eq!(a.probe_ok(0), Err(Refusal::NotHalfOpen));
        assert_eq!(snapshot(&a), before);
    }

    #[test]
    fn closed_opens_at_fails_and_success_resets() {
        let mut a = deep();
        for i in 1..DEEP.fails {
            a.tick();
            a.call_fail(0).unwrap();
            assert_eq!((a.mode(0), a.count(0)), (Mode::Closed, i));
        }
        a.tick();
        a.call_ok(0).unwrap();
        assert_eq!((a.mode(0), a.count(0)), (Mode::Closed, 0));
        open(&mut a, 0);
        assert_eq!(a.count(0), 0);
        assert_eq!(a.mode(1), Mode::Closed);
    }

    #[test]
    fn open_counts_ticks_and_goes_half_open_at_cool() {
        let mut a = deep();
        open(&mut a, 0);
        for i in 1..DEEP.cool {
            a.tick();
            assert_eq!((a.mode(0), a.count(0)), (Mode::Open, i));
        }
        a.tick();
        assert_eq!((a.mode(0), a.count(0)), (Mode::HalfOpen, 0));
        // Further ticks leave a half-open breaker alone.
        a.tick();
        assert_eq!((a.mode(0), a.count(0)), (Mode::HalfOpen, 0));
    }

    #[test]
    fn probes_close_after_run_of_successes() {
        let mut a = deep();
        open(&mut a, 0);
        cool(&mut a, 0);
        for i in 1..DEEP.probes {
            a.tick();
            a.probe_ok(0).unwrap();
            assert_eq!((a.mode(0), a.count(0)), (Mode::HalfOpen, i));
        }
        a.tick();
        a.probe_ok(0).unwrap();
        assert_eq!((a.mode(0), a.count(0)), (Mode::Closed, 0));
    }

    #[test]
    fn probe_failure_reopens() {
        let mut a = deep();
        open(&mut a, 0);
        cool(&mut a, 0);
        a.probe_ok(0).unwrap();
        a.probe_fail(0).unwrap();
        assert_eq!((a.mode(0), a.count(0)), (Mode::Open, 0));
        assert_eq!(a.tokens(), 0);
    }

    #[test]
    fn hedge_needs_open_primary_and_usable_secondary() {
        let mut a = deep();
        open(&mut a, 0);
        a.tick();
        a.tick();
        a.call_fail(1).unwrap();
        assert_eq!(a.count(1), 1);
        a.hedge().unwrap();
        // Hedge is a success on the secondary, which resets its failure run.
        assert_eq!((a.mode(1), a.count(1)), (Mode::Closed, 0));
        assert_eq!(a.tokens(), 0);
        assert_eq!((a.mode(0), a.count(0)), (Mode::Open, 2));

        // Secondary open: no hedge.
        let mut a = deep();
        open(&mut a, 0);
        open(&mut a, 1);
        a.tick();
        assert_eq!(a.hedge(), Err(Refusal::NoHedge));
    }

    #[test]
    fn hedge_counts_as_probe_on_half_open_secondary() {
        let mut a = deep();
        open(&mut a, 1);
        cool(&mut a, 1);
        open(&mut a, 0);
        a.tick();
        a.hedge().unwrap();
        assert_eq!((a.mode(1), a.count(1)), (Mode::HalfOpen, 1));
    }

    #[test]
    fn hedge_refused_without_secondary() {
        let mut a = Admission::new(DEEP, 1);
        open(&mut a, 0);
        a.tick();
        assert_eq!(a.hedge(), Err(Refusal::NoHedge));
    }

    #[test]
    #[should_panic]
    fn out_of_range_backend_panics() {
        let mut a = deep();
        let _ = a.call_ok(2);
    }
}
