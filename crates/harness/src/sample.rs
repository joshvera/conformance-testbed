//! Sampled probes: at most a few inputs of each action tried in each state, where an action
//! has too many to try them all (a conf change has 28 per node in raft-rs). Which ones is
//! a function of the state and the input alone, so a state's sample is the same in every
//! walk and replay: a pass a seed's `seen` set records for it holds wherever it is reached,
//! and a shrunk case meets the same probes. Different states try different inputs, so over a
//! walk every input of the action is tried somewhere.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::Input;
use crate::audit::fnv;

/// The most inputs of one action probed in a state; 0 for all of them.
static CAP: AtomicUsize = AtomicUsize::new(0);

/// Probes at most `per_action` inputs of each action in each state from now on, in this
/// process; `None` probes every input. `HARNESS_PROBES_PER_ACTION`, if set, wins.
pub fn cap_probes(per_action: Option<usize>) {
    CAP.store(per_action.unwrap_or(0), Ordering::Relaxed);
}

fn cap() -> usize {
    std::env::var("HARNESS_PROBES_PER_ACTION")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| CAP.load(Ordering::Relaxed))
}

/// The probes to try in the state written `state`: all of `probes`, or with a cap, for each
/// action with more inputs than it, the cap's inputs of least hash with the state; in the
/// order of `probes` either way.
pub(crate) fn probes<'p>(probes: &'p [Input], state: &str) -> Vec<&'p Input> {
    pick(probes, state, cap())
}

fn pick<'p>(probes: &'p [Input], state: &str, cap: usize) -> Vec<&'p Input> {
    if cap == 0 {
        return probes.iter().collect();
    }
    let mut by_action: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, p) in probes.iter().enumerate() {
        by_action.entry(p.action.as_str()).or_default().push(i);
    }
    let state = fnv(state);
    let mut keep = vec![false; probes.len()];
    for mut ids in by_action.into_values() {
        if ids.len() > cap {
            let hash = |i: &usize| fnv(&format!("{state}|{}", probes[*i].args));
            ids.sort_by_cached_key(hash);
            ids.truncate(cap);
        }
        for i in ids {
            keep[i] = true;
        }
    }
    probes
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn inputs() -> Vec<Input> {
        let mut out: Vec<Input> = (0..28)
            .map(|c| Input {
                action: "cc".into(),
                args: json!([c]),
            })
            .collect();
        out.push(Input {
            action: "tick".into(),
            args: json!([]),
        });
        out
    }

    #[test]
    fn a_cap_keeps_small_actions_whole_and_samples_big_ones() {
        let all = inputs();
        let picked = pick(&all, "s1", 5);
        assert_eq!(picked.iter().filter(|p| p.action == "cc").count(), 5);
        assert!(picked.iter().any(|p| p.action == "tick"));
        assert_eq!(pick(&all, "s1", 0).len(), all.len());
    }

    #[test]
    fn the_sample_is_a_function_of_the_state() {
        let all = inputs();
        assert_eq!(pick(&all, "s1", 5), pick(&all, "s1", 5));
        // Over many states every input is tried.
        let mut tried = std::collections::HashSet::new();
        for s in 0..200 {
            for p in pick(&all, &format!("s{s}"), 5) {
                tried.insert(p.args.to_string());
            }
        }
        assert_eq!(tried.len(), all.len());
    }
}
