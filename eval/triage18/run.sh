#!/usr/bin/env bash
# Triage (eval/RULE.md item 18, Runs): three fresh claude-fable-5-2 agents per mutant in
# eval/stage3_18.json's "triage" list, one run each, no tools, from an empty directory.
# No tools at all: --tools "" drops only built-ins, so the flags after it also drop MCP
# servers, the user's settings (its advisor tool) and CLAUDE.md. Auth stays OAuth.
# Replies go to eval/triage18/ID.N.txt; a reply already there is not rerun.
set -euo pipefail
cd "$(dirname "$0")/../.."
P=$(mktemp -d); W=$(mktemp -d)
python3 -I eval/triage18/make_prompts.py "$P"
one() {
  local id=$1 n=$2 out="eval/triage18/$1.$2.txt"
  [ -s "$out" ] && return 0
  (cd "$W" && claude -p --model claude-fable-5-2 --tools "" --safe-mode --strict-mcp-config --setting-sources "" --disable-slash-commands --no-session-persistence < "$P/$id.txt") > "$out.tmp" && mv "$out.tmp" "$out"
}
export -f one; export P W
for f in "$P"/*.txt; do id=$(basename "$f" .txt); for n in 1 2 3; do echo "$id $n"; done; done |
  xargs -P "${JOBS:-6}" -n 2 bash -c 'one "$0" "$1" || echo "FAILED $0.$1"'
ls eval/triage18/*.txt | wc -l
