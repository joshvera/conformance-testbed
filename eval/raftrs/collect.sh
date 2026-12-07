#!/usr/bin/env bash
# Collect a raftrs.yml run's results from its job logs (artifact zips are blocked here).
# Usage: eval/raftrs/collect.sh RUN_ID OUT_DIR
# Every job's tarball holds the whole eval/runs/raftrs directory, committed files included,
# so a file is taken from a job only where it differs from the run's own commit. Unpacking
# every tarball over one directory lets a stale committed copy overwrite a fresh result.
set -euo pipefail
run=$1; out=$2; R=repos/joshvera/conformance-testbed
sha=$(gh api $R/actions/runs/$run --jq .head_sha)
mkdir -p "$out/logs" "$out/runs"
for j in $(gh api "$R/actions/runs/$run/jobs?per_page=100" --jq '.jobs[]|select(.name|test("^run"))|.id'); do
  gh api $R/actions/jobs/$j/logs > "$out/logs/$j.log"
done
for l in "$out"/logs/*.log; do
  d=$(mktemp -d)
  sed -n '/=====BEGIN-TGZ=====/,/=====END-TGZ=====/p' "$l" | grep -v "TGZ=====" \
    | sed 's/^[0-9TZ:.-]* //' | tr -d '\n' | base64 -d 2>/dev/null | tar xzf - -C "$d" 2>/dev/null || true
  for f in "$d"/eval/runs/raftrs/*.jsonl; do
    [ -e "$f" ] || continue
    b=$(basename "$f")
    git show "$sha:eval/runs/raftrs/$b" 2>/dev/null | cmp -s - "$f" || cp "$f" "$out/runs/$b"
  done
  rm -rf "$d"
done
# Files no job changed (unviable mutants) are the committed ones.
for f in $(git ls-tree --name-only "$sha" eval/runs/raftrs/); do
  [ -e "$out/runs/$(basename "$f")" ] || git show "$sha:$f" > "$out/runs/$(basename "$f")"
done
