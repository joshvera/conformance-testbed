#!/usr/bin/env bash
# The pre-registered campaign (PREREG.md): 10 runs of v3.5.5 with defrag faults, 10 of v3.5.6,
# 5 of v3.5.5 without defrag; 180 s each, 3 at a time. usage: campaign.sh BIN_DIR OUT
# SEED_BASE (default 0) offsets the seeds; MONITOR_ARGS go to monitor.py (amendment 2: --slack 1).
set -u
BIN=$1; OUT=$2; here=$(cd "$(dirname "$0")" && pwd)
B=${SEED_BASE:-0}
list=()
for s in $(seq $B $((B + 9))); do list+=("3.5.5:$s:"); list+=("3.5.6:$s:"); done
for s in $(seq $B $((B + 4))); do list+=("3.5.5:$s:--no-defrag"); done
i=0
for item in "${list[@]}"; do
  IFS=: read v s flag <<< "$item"
  name=$v-$s; [ -n "$flag" ] && name=$v-clean-$s
  ( python3 "$here/run.py" "$BIN/$v" "$OUT/$name" "$s" 180 $flag --port-base $((25000 + (i % 3) * 100)) \
      && python3 "$here/monitor.py" "$OUT/$name" ${MONITOR_ARGS:-} > "$OUT/$name/monitor.json" ) &
  i=$((i + 1)); [ $((i % 3)) -eq 0 ] && wait
done
wait; echo done
