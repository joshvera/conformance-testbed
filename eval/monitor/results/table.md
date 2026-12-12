| fault | runs | monitor fired | properties (runs) | raft-rs panic (a) | driven walks (b) | new |
|---|---|---|---|---|---|---|
| clean | 20 | 0 |  | 0 | n/a |  |
| append_bump_term | 5 | 5 | append_agree (2), applied_agree (5) | 0 | caught |  |
| append_drop_last | 5 | 5 | load_not_older (5) | 5 | missed |  |
| append_skip_odd | 5 | 5 | load_not_older (5) | 5 | caught |  |
| append_twice_stale | 5 | 5 | append_agree (3), applied_agree (5) | 0 | missed | yes |
| apply_uncommitted | 5 | 5 | applied_agree (5) | 0 | n/a | yes |
| commit_plus | 5 | 0 |  | 5 | missed |  |
| commit_skip | 5 | 0 |  | 0 | missed |  |
| commit_zero | 5 | 5 | load_not_older (5) | 0 | missed | yes |
| hs_no_vote | 5 | 5 | load_not_older (5) | 0 | caught |  |
| hs_old_commit | 5 | 5 | load_not_older (5) | 0 | missed | yes |
| hs_skip | 5 | 5 | load_not_older (5), one_vote (3) | 0 | caught |  |
| hs_term_minus | 5 | 5 | load_not_older (5) | 0 | caught |  |
| nosync | 5 | 5 | applied_agree (2), load_not_older (5), one_vote (1) | 5 | n/a |  |
| restart_commit_zero | 5 | 5 | load_not_older (5) | 0 | missed | yes |
| restart_drop_vote | 5 | 5 | load_not_older (5) | 0 | caught |  |
| restart_fresh | 5 | 5 | append_agree (2), applied_agree (4), load_not_older (5), one_leader (2), one_vote (5) | 5 | caught |  |
| restart_term_zero | 5 | 5 | applied_agree (1), load_not_older (5), one_vote (2) | 0 | caught |  |
| restart_truncate | 5 | 5 | load_not_older (5) | 5 | missed |  |

{
 "false_alarm_runs": 0,
 "clean_runs": 20,
 "clean_restarts_judged": 250,
 "clean_restarts_undetermined": 0,
 "new_catches": [
  "append_twice_stale",
  "apply_uncommitted",
  "commit_zero",
  "hs_old_commit",
  "restart_commit_zero"
 ],
 "new_catches_no_walk_baseline": [
  "apply_uncommitted"
 ]
}
