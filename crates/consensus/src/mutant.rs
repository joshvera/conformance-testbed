//! Mutant switching for the generated mutants of `eval/quiescence/mutate.py` (F0009, PREREG
//! items 2 and 6): every mutant of a module is compiled in, and at most one is on at a time,
//! per thread. A mutant's site records when a run executes it, which is its reach.

use std::cell::Cell;

thread_local! {
    static ON: Cell<Option<u32>> = const { Cell::new(None) };
    static HIT: Cell<bool> = const { Cell::new(false) };
    static SPINS: Cell<u64> = const { Cell::new(0) };
}

/// The most passes of the module's loops one run may take before [`spin`] calls it a spin.
pub const MOST_SPINS: u64 = 10_000;

/// What [`spin`] panics with: a mutant that loops forever inside one call.
pub const SPUN: &str = "mutant spins";

/// Turns mutant `id` on (or none), and forgets whether it was reached and how long it spun.
pub fn set(id: Option<u32>) {
    ON.with(|on| on.set(id));
    HIT.with(|hit| hit.set(false));
    SPINS.with(|s| s.set(0));
}

/// One pass of a loop of the module's: panics with [`SPUN`] past [`MOST_SPINS`] since [`set`],
/// so a mutant that never leaves a loop ends its run instead of hanging it.
pub fn spin() {
    let n = SPINS.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    if n > MOST_SPINS {
        std::panic::panic_any(SPUN);
    }
}

/// Whether the mutant on has had its site executed since [`set`].
pub fn reached() -> bool {
    HIT.with(Cell::get)
}

/// Records that a hand-written bug's deviation ran (`jobs_v2`): reach for bugs that aren't
/// switched by id.
pub fn reach() {
    HIT.with(|hit| hit.set(true));
}

fn here(id: u32) -> bool {
    let on = ON.with(Cell::get) == Some(id);
    if on {
        HIT.with(|hit| hit.set(true));
    }
    on
}

/// A deleted statement's guard: whether mutant `id`, which deletes it, is on.
pub fn deleted(id: u32) -> bool {
    here(id)
}

/// A comparison `c`, replaced by its boundary twin `twin` (`<` for `<=` and so on) where
/// mutant `id` is on.
pub fn pick(id: u32, c: bool, twin: bool) -> bool {
    if here(id) { twin } else { c }
}

/// A condition `c`, negated where mutant `id` is on.
pub fn flip(id: u32, c: bool) -> bool {
    if here(id) { !c } else { c }
}
