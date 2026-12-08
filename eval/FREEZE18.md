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
- The admission test's outputs were committed on their own (1be4232) by the 3c machine, not in
  the freeze commit. `check18.py`'s frozen-files check took the commit adding
  eval/clean18/ as the freeze and so failed on the mutant sets that follow it. It now takes the
  commit adding the mutant sets as the freeze and requires eval/clean18/ in that commit's
  tree; the mutant sets were then made again at the new parent (a first set made at 1be4232
  was discarded; same counts).
- After stage 1 (ae2c99d), eval/triage18/make_prompts.py, run.sh and tally.py were added to
  run the frozen triage prompt (PROMPT.md, unchanged) and take the majority. They substitute
  the mutant's diff (a unified diff is made for deletion mutants), the spec and the
  implementation at the mutant sets' commit. The agents run as `claude -p --model
  claude-fable-5-2` with no tools, so each prompt also carries Claude Code's own system prompt.
  The cloud container could not run them (not signed in), so they ran on the 3c machine.
- Defect found after stage 1 (reported beside the verdicts, item 18 Runs: once stage 1
  starts nothing voids). From e2b2383 on, the full `check18.py` fails one fixture ("stage-3
  runs before triage was not refused by report3c.py"). The fixture works in a clone of HEAD,
  which now holds the real triage18.json, and `stage3_order_violations` compares against the
  first commit that added triage18.json, which is the real one, so the fixture's re-added copy
  is not used. The real order check is unaffected: the real triage commit e2b2383 precedes
  every stage-3 run. The rule's triggers read the freeze commit on a fresh clone. There
  (88b9df8) the full check18 passes. No code was changed. The later stages
  (`sufficiency`, `replay`, `report`) are run as `run3c.sh --addendum` would run them after
  its check18 line, by hand, with their commands unchanged.
- After the report (d20fd20), the branch merged main and moved to spock trunk for the
  testbed gate. Main's driver contract (`DriverError::Broken`/`Unmodelled`) and
  regenerated `generated.rs` came in, and three specs (defrag, locks, placement) now write
  Boolean `any` as `exists`. Trunk refuses `any` there, and 19890ce can't parse `exists`.
  So reproduce item 18's runs at d20fd20 with spock 19890ce, not at later commits.
