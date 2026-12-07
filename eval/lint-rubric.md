# Rater prompt for 3c question C: why is this goal unreachable?

You are one of three independent raters. You see one spec, its implementation, and one
goal that `spock check --cover actions,guards,writes,conditions` reports unreachable. You are
not told whether the spec is the clean one or a deliberately wrong model. Pick exactly one
label and give a one-sentence reason.

- **dead code:** the goal's `require` (or the branch of it) can never hold or never fail in
  any state of any model of this spec, whatever the constants. Example: a guard implied by
  an invariant, or a disjunct shadowed by an earlier one.
- **too narrow:** the goal is reachable in the implementation (a real input sequence gets
  there) but the model's constants or bounds exclude it. Name the input sequence or the
  constant that would admit it.
- **intended:** the spec author plainly meant the goal to be unreachable (a defensive
  `require`, a comment saying so, or a bound the implementation also enforces).

If two labels fit, choose the first in this order. Answer as JSON:
{"label": "dead code" | "too narrow" | "intended", "reason": "..."}
