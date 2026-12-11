#!/usr/bin/env bash
# The pre-registered campaign (PREREG.md): 20 clean runs and 5 runs per applicable fault,
# 40 s each, 4 clusters at a time on distinct ports. Results: OUT/<name>-<seed>/monitors.json.
# usage: campaign.sh RNODE OUT
set -u
RNODE=$1; OUT=$2; SECS=${SECS:-40}; JOBS=${JOBS:-4}
FAULTS="append_drop_last append_skip_odd append_twice_stale append_bump_term hs_skip hs_no_vote hs_term_minus hs_old_commit commit_skip commit_plus commit_zero restart_fresh restart_drop_vote restart_truncate restart_commit_zero restart_term_zero nosync apply_uncommitted"
here=$(cd "$(dirname "$0")" && pwd)
list=()
for s in $(seq 0 19); do list+=("clean:$s"); done
for f in $FAULTS; do for s in 0 1 2 3 4; do list+=("$f:$s"); done; done
run() {
  local item=$1 slot=$2 name=${1%%:*} seed=${1##*:}
  local fault=$name; [ "$name" = clean ] && fault=""
  local d=$OUT/$name-$seed
  rm -rf "$d"
  python3 "$here/cluster.py" "$RNODE" "$d" "$seed" "$SECS" $((22000 + slot * 10)) "$fault"
  python3 "$here/monitors.py" "$d" > "$d/monitors.json"
}
i=0
for item in "${list[@]}"; do
  run "$item" $((i % JOBS)) &
  i=$((i + 1))
  if [ $((i % JOBS)) -eq 0 ]; then wait; fi
done
wait
echo done
