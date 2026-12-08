#!/usr/bin/env bash
# Usage: profile.sh <outdir> <file.lean>...   (run from the Lake package root)
# For each file: wall time, peak RSS, and Lean's per-category profile.
set -uo pipefail
out=$1; shift
mkdir -p "$out"
for f in "$@"; do
  name=$(echo "$f" | tr '/' '_')
  /usr/bin/time -f "WALL %e s  MAXRSS %M KB" -o "$out/$name.time" \
    lake env lean ${LEAN_EXTRA:-} -Dprofiler=true -Dprofiler.threshold=20 "$f" > "$out/$name.prof" 2>&1
  echo "== $f: $(cat "$out/$name.time")"
done
