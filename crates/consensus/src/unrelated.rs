//! Hypothesis's UnrelatedCall state machine (HypothesisWorks/hypothesis,
//! hypothesis-python/tests/nocover/test_stateful.py) as a system: a bundle of added values,
//! and a record of which calls were made. `check` is the source's `invariant` rule.

use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub struct Calls {
    added: BTreeSet<i64>,
    called_f: bool,
    called_unrelated: bool,
}

impl Calls {
    pub fn add_a(&mut self, a: i64) {
        self.added.insert(a);
    }

    /// Uses `v` from the bundle; None when it isn't there.
    pub fn f(&mut self, v: i64) -> Option<()> {
        if !self.added.contains(&v) {
            return None;
        }
        self.called_f = true;
        Some(())
    }

    /// None until something was added.
    pub fn unrelated(&mut self, _value: i64) -> Option<()> {
        if self.added.is_empty() {
            return None;
        }
        self.called_unrelated = true;
        Some(())
    }

    /// The source's `invariant` rule, which may always run.
    pub fn check(&self) -> Result<(), String> {
        Ok(())
    }

    pub fn added(&self) -> &BTreeSet<i64> {
        &self.added
    }

    pub fn called_f(&self) -> bool {
        self.called_f
    }

    pub fn called_unrelated(&self) -> bool {
        self.called_unrelated
    }
}
