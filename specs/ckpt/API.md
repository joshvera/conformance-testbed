# `consensus::ckpt` API

Implements `specs/ckpt/ckpt.spock`, model `small` (R 5, V 8, LOG 3, WINDOW 2).

```rust
#[derive(Clone, Debug)]
pub struct Checkpoints { /* private */ }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal { Disagree, EmptyHash, ShortLog, ViewChange }

impl Checkpoints {
    /// `reports[r]` is replica r's report; log 0, no view change.
    pub fn new(reports: &[u32], log_cap: u32, window: u32) -> Checkpoints;
    pub fn report(&mut self, replica: usize, hash: u32);
    pub fn execute(&mut self);
    pub fn compact(&mut self);
    pub fn suspect(&mut self);
    pub fn install(&mut self);
    /// Takes the step, or refuses and changes nothing.
    pub fn stabilize(&mut self) -> Result<(), Refusal>;

    pub fn report_of(&self, replica: usize) -> u32;
    pub fn log_len(&self) -> u32;
    pub fn in_view_change(&self) -> bool;
}
```

State mapping: `reports[r]` = `report_of(r)`; `log` = `log_len()` (`log_cap` = LOG,
`window` = WINDOW); `view_change` = `in_view_change()`. Actions map one to one to the
methods of the same name. A refusal names a `require` of `stabilize` that fails, in the
spec's order: `Disagree`, `EmptyHash`, `ShortLog`, `ViewChange`.
