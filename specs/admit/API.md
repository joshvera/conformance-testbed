# `consensus::admit` API

Implements `specs/admit/admit.spock`, model `deep` (BUCKET 2, FAILS 6, COOL 4, PROBES 6;
two backends, 0 and 1).

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode { Closed, Open, HalfOpen }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal { NoToken, NotClosed, NotHalfOpen, NoHedge }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits { pub bucket: u32, pub fails: u32, pub cool: u32, pub probes: u32 }

#[derive(Clone, Debug)]
pub struct Admission { /* private */ }

impl Admission {
    /// A full bucket and `backends` closed breakers with count 0.
    pub fn new(limits: Limits, backends: usize) -> Admission;
    pub fn tick(&mut self);
    /// Each takes the step, or refuses and changes nothing.
    pub fn call_ok(&mut self, backend: usize) -> Result<(), Refusal>;
    pub fn call_fail(&mut self, backend: usize) -> Result<(), Refusal>;
    pub fn probe_ok(&mut self, backend: usize) -> Result<(), Refusal>;
    pub fn probe_fail(&mut self, backend: usize) -> Result<(), Refusal>;
    pub fn hedge(&mut self) -> Result<(), Refusal>;

    pub fn tokens(&self) -> u32;
    pub fn mode(&self, backend: usize) -> Mode;
    pub fn count(&self, backend: usize) -> u32;
}
```

State mapping: `tokens` = `tokens()`; `breakers[b].mode` = `mode(b)`; `breakers[b].count`
= `count(b)`. Actions map one to one to the methods of the same name. A refusal names the
first `require` of the action that fails, in the spec's order: the token require is
`NoToken`; `breakers[b].mode == Closed` is `NotClosed`; `== HalfOpen` is `NotHalfOpen`;
hedge's second require is `NoHedge`.
