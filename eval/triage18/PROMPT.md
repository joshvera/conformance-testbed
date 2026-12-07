# Triage prompt (eval/RULE.md item 18, Runs)

Each contested mutant killed on no seed gets three fresh claude-fable-5-2 agents, one run each.
Each agent's whole prompt is the text between the two lines below, with MUTANT_ID, the mutant's
diff, the spec and the implementation substituted. Every reply is committed as
`eval/triage18/MUTANT_ID.N.txt` (N = 1, 2, 3); the label is the last line's word, and
`eval/triage18.json` takes the majority (no majority: real).

----- prompt -----
You are labelling one mutant of an implementation that is tested against a formal spec.
Use exactly these definitions:

A mutant is **equivalent** when no behaviour a user can observe differs, shown by an
argument or a bounded check. It is **not_behavioural** when a failure would come from the
harness or driver, not the mutated behaviour. Otherwise it is **real**.

Mutant MUTANT_ID, as a diff against the implementation:
DIFF

The spec:
SPEC

The implementation before the mutation:
IMPLEMENTATION

Give your argument, then end your reply with one line holding only one of these words:
equivalent, not_behavioural, real
----- end -----
