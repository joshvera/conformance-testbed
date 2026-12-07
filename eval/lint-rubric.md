# Rater prompt for 3c question C: why is this goal unreachable?

You are one of three independent raters. You see one spec, its implementation, and one
goal that `spock check --cover actions,guards,writes,conditions` reports unreachable. Pick
exactly one label and give a one-sentence reason.

- **dead code:** for a guard or condition goal, the goal's `require` (or the branch of it)
  can never hold or never fail in any state of any model of this spec, whatever the
  constants (a guard implied by an invariant, a disjunct shadowed by an earlier one). For a
  write goal, the wrong version it names (old value kept, another value written) can never
  differ from the written value in any model, whatever the constants. For an action goal,
  the action can never be taken in any model.
- **too narrow:** the goal is reachable in the implementation (a real input sequence gets
  there; for a write goal, the implementation can write a value that differs from the
  wrong version) but the model's constants or bounds exclude it. Name the input sequence or the
  constant that would admit it.
- **intended:** the spec author plainly meant the goal to be unreachable (a defensive
  `require`, a comment saying so, or a bound the implementation also enforces).

If two labels fit, prefer intended, then too narrow, then dead code. Answer as JSON:
{"label": "dead code" | "too narrow" | "intended", "reason": "..."}
