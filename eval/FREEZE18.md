# Addendum freeze notes (eval/RULE.md item 18)

- The admission test first ran in a cloud container at 9bafc26 to 7ba1214, one target at a
  time. It was stopped by the container before finishing: hints_v3 had walked D60, D300 and W60
  (seeds 0 to 49) and part of S60; no other target had finished an arm. Its outputs were
  deleted without being read for alarms, and no summary (eval/clean18/T.json) was written. The
  test was then run once, from scratch, for all six targets on the 3c machine
  (`eval/run3c.sh --addendum clean`, targets in parallel), at the commit its outputs record.
- Mutant sets were made twice in the cloud at earlier commits (same counts per target:
  hints_v3 44/25, sweep 50/19, defrag 36/13, ckpt 28/20, admit 57/31, placement 46/26
  implementation/spec) and discarded; the frozen sets are made by `run3c.sh --addendum
  mutants` at the freeze's parent.
- `run3c.sh --addendum clean` was changed to run targets in parallel and skip a target whose
  summary exists, after the first run was stopped.
