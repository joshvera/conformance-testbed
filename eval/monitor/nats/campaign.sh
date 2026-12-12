#!/usr/bin/env bash
# The pre-registered campaign (PREREG.md): A = 2.12.1 kill + flip x10, B = 2.12.1 kill only x5,
# C = 2.12.9 kill + flip x10; 120 s each, 3 at a time. usage: campaign.sh BIN_DIR OUT
# BIN_DIR holds v2.12.1/nats-server and v2.12.9/nats-server.
set -u
BIN=$1; OUT=$2; here=$(cd "$(dirname "$0")" && pwd)
list=()
for s in $(seq 0 9); do list+=("A:v2.12.1:$s:"); list+=("C:v2.12.9:$s:"); done
for s in $(seq 0 4); do list+=("B:v2.12.1:$s:--no-flip"); done
i=0
for item in "${list[@]}"; do
  IFS=: read arm v s flag <<< "$item"
  name=$arm-$v-$s
  ( python3 "$here/run.py" "$BIN/$v" "$OUT/$name" "$s" 120 $flag --port-base $((26000 + (i % 3) * 100)) > "$OUT/$name.out" 2>&1
    python3 "$here/monitor.py" "$OUT/$name" > "$OUT/$name/monitor.json" ) &
  i=$((i + 1)); [ $((i % 3)) -eq 0 ] && wait
done
wait; echo done
