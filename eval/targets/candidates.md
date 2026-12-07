# Candidate targets for the 3c addendum (eval/RULE.md item 18)

Every spec measured for the addendum, and every implementation attempt, with date and
commit. Reach is `eval/reach.py` (100 walks per scheme); "rare" is the best arm's count of
100 for goals under 30. Kill runs were made only where stated, all before item 18 existed.

## Specs

| spec | first measured | commit | reach gate | rare goals (best arm, of 100) | notes |
|---|---|---|---|---|---|
| `specs/lsm/lsm.spock` small | 2026-12-07 | 6c3ae15 | passes (d300 min 19) | writes: 4 | kills run (47/47 killed) |
| `specs/locks/locks.spock` small | 2026-12-07 | 6c3ae15 | fails | none | kills run (46/46) |
| `specs/locks/locks.spock` deep | 2026-12-07 | 6c3ae15 | passes (25) | conditions: 1 | |
| `specs/admit/admit.spock` small, deep (moved from `eval/targets/specs/`, same blob 408f94fb) | 2026-12-07 | cbf04ef | small fails; deep passes (w60 10) | deep writes: 2 | cover and walk model `deep`; spec, API and driver committed before its agent |
| `eval/targets/specs/ebr.spock` small, deep | 2026-12-07 | cbf04ef | fails | none | spec only |
| `eval/targets/specs/buddy.spock` small | 2026-12-07 | cbf04ef | fails | none | spec only |
| `specs/hints/hints.spock` small | 2026-12-07 | 1b69760 | passes (d300 min 1) | actions 0; guards 0, 1, 2; writes 1 ×4 | kills run on main and control (below) |
| `specs/sweep/sweep.spock` small | 2026-12-07 | 00f5aa6 | passes (d300 min 1) | actions 1; writes 1 ×9 | spec only; a first version (branch in `deliver`) reached 5.2% of D60 walks, not committed |
| `specs/defrag/defrag.spock` small | 2026-12-07 | this commit | passes (d300 min 1) | actions 1; writes 0 ×3, 1 ×2, 3 ×5 | spec only; screened with `screen.py` before this log entry |
| `specs/ckpt/ckpt.spock` small | 2026-12-07 | this commit | passes (w60 min 1) | actions 0; guards 0, 0, 1; writes 0 ×4 | spec only; screened before this log entry (a 2.1M-state first version, R 5 with a `stable` field, was cut down) |
| `specs/placement/placement.spock` small, rev 1 (K 7) | 2026-12-07 | 4c062a1 | fails (d300 min 100: every rare goal at 0 of 100) | actions 0; guards 0, 0, 0; writes 0 ×10 | screen: guards goals 0.05% to 0.15% of D60 walks, 0.5% to 0.6% of D300 |
| `specs/placement/placement.spock` small, rev 2 (K 6) | 2026-12-07 | 338290c | passes (d300 min 3) | actions 0; guards 3, 3, 4; writes 0 ×4, 3 ×6 | screen: guards goals 0 to 0.35% of D60 walks, 1.1% to 1.5% of D300; cover and walk model `small`; API and driver committed before its agent | second guards design (permutation of shards back on preferred nodes, rare require first); cover and walk model `small` |

## Implementation attempts

| module | spec | cover / walk model | agent started after | spec blob | API blob | agent model | agent time (UTC) | implementation commit | driver commit | kills run | admitted at |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `hints` (main) | hints | small / small | 0384a52 | e345ff8d | API.md + BRIEF.md | this session's model | Dec 7, about 14:03 | f7fad72 | f7fad72 | yes (3 contested) | never (not admissible) |
| `hints_control` | hints | small / small | 0384a52 | e345ff8d | API.md | this session's model | Dec 7, about 14:03 | f7fad72 | f7fad72 | yes (3 contested) | never (not admissible) |
| `hints_v3` | hints | small / small | ba0dac1 | e345ff8d | 638eb4a3 (`API_v3.md`) | claude-opus-5-5 | 14:49:49 to 14:52:14 (ran 69 s) | 06f3410 | 8112b9c (after) | no | pending |
| `sweep` | sweep | small / small | ba0dac1 | 44543fba | f8a16c31 | claude-opus-5-5 | 14:49:49 to 14:52:14 (ran 123 s) | 06f3410 | 8112b9c (after) | no | pending |
| `defrag` | defrag | small / small | ba0dac1 | a6bbe099 | f8003985 | claude-opus-5-5 | 14:49:49 to 14:52:14 (ran 41 s) | 06f3410 | 8112b9c (after) | no | pending |
| `ckpt` | ckpt | small / small | ba0dac1 | 4885225d | 5eb46b9b | claude-opus-5-5 | 14:49:49 to 14:52:14 (ran 40 s) | 06f3410 | 8112b9c (after) | no | pending |
| `admit` | admit | deep / deep | 38beb96 | 408f94fb | dec2fddb | claude-opus-5-5 | 15:06:52 to 15:07:57 (ran 54 s) | 716edf5 | 38beb96 (before) | no | pending |
| `placement` | placement rev 2 | small / small | 9fe4b7b | e3e64d14 | 834800ff | claude-opus-5-5 | 15:11:05 to 15:12:09 (ran 52 s) | this commit's parent | 55bc1ed, fixed 9fe4b7b (`r#gen`), both before | no | pending |

Each agent's exact prompt and these facts are in `eval/targets/agents/<module>/`. The
prompt is `specs/PROMPT.md` at ba0dac1 (blob b56865f8) with paths substituted and a working
directory line. Every agent started after the commit named and read the spec and API from
disk, where they matched that commit's blobs. Times are bounded by commit times; run
lengths are the agent tool's reported durations.

Every attempt was the agent's first. The admit agent made no repairs. The placement agent's first compile failed on the reserved word `gen` in a private field, which it renamed; no repair was used. Agents saw only the spec, the API file and the prompt
(the hints_v3 agent edited one of its own unit tests once after its first test run). The
sweep agent noted that `sweep.spock`'s header comment still describes `truncate_hints`
from hints; it followed the action's code. The comment is left as committed.

## Clean measures (D60, 100 walks, scratch worktree with main's peek harness)

| target | one walk | extra walks per seed (actions, guards, writes) | clean walks and witnesses |
|---|---|---|---|
| hints_v3 | 0.3 s | 1, 1, 7 | all pass |
| admit (deep) | under 0.05 s | 3, 4, 10 | all pass |
| placement | 0.2 s | 1, 2, 6 | all pass |
| sweep | 0.3 s | 1, 1, 15 | all pass |
| defrag | 0.2 s | 1, 1, 9 | all pass |
| ckpt | 0.2 s | 3, 5, 11 | all pass |

Pools are not frozen and no kill run has been made; both wait for item 18 to freeze.
