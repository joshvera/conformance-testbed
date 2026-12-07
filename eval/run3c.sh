#!/usr/bin/env bash
# Run 3c (eval/RULE.md v4), one stage at a time, from the freeze commit.
#
#   eval/run3c.sh measure   # timing: t_walk per arm, families, corpora R, replay times
#   eval/run3c.sh base      # stage 1: every viable mutant, every arm, seeds 0-9, base budget
#   eval/run3c.sh list      # contested lists: eval/stage3.json (who to triage by hand)
#   (triage by hand into eval/triage3c.json, commit it)
#   eval/run3c.sh replay    # stage 3: families and corpora on the listed mutants, seeds 0-49
#                           # (Multi-Paxos 0-29) in every arm
#   eval/run3c.sh report    # eval/report3c.md
#
# Needs SPOCK_BIN (the freeze's spock) and ../raft-vote-testbed at its freeze commit. Each
# stage resumes where it stopped (`--resume`). measure must run on an otherwise idle machine:
# its times set every budget.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${SPOCK_BIN:?set SPOCK_BIN to the spock binary named in the freeze}"
PAIRS=(paxos paxos1 two-phase raft multipaxos)
file() { echo "${1//-/_}"; }

# Arms that run for a pair: d60, s60, and d300/w60 unless their walks are D60's (item 4).
arms() {
  local p; p=$(file "$1")
  python3 -I - "$p" <<'EOF'
import json, sys
c = json.load(open(f"eval/corpus/{sys.argv[1]}.json"))
same = c.get("identical_to_d60", {})
print(" ".join(["d60"] + [a for a in ("d300", "w60") if not same.get(a)] + ["s60"]))
EOF
}

# Mutant ids of a set for a pair in stage 1 (the Multi-Paxos sample only), as --mutant flags.
sample_flags() {
  local p=$1 set=$2
  [ "$p" = multipaxos ] || return 0
  python3 -I - "$set" <<'EOF'
import json, sys
s = json.load(open("eval/mutants/multipaxos-3c.json"))
ids = s["spec"] if sys.argv[1] == "spec" else s["implementation"]
want = "-del-" if sys.argv[1] == "del" else None
for i in ids:
    if sys.argv[1] == "spec" or (want is None) == ("-del-" not in i):
        print("--mutant", i)
EOF
}

stage3_flags() {
  python3 -I - "$(file "$1")" "$2" <<'EOF'
import json, sys
s = json.load(open("eval/stage3.json"))["runs"].get(sys.argv[1], {}).get(sys.argv[2], [])
for i in s:
    print("--mutant", i)
EOF
}

case "${1:-}" in
measure)
  for p in "${PAIRS[@]}"; do
    for a in d60 d300 w60 s60; do
      cargo xtask eval measure "$p" --arm "$a" --first-seed 1000 --seeds 20
    done
    python3 -I eval/corpus3c.py "$(file "$p")"
    cargo xtask eval replay-time "$p" --repeat 5
  done
  ;;
base)
  for p in "${PAIRS[@]}"; do
    for set in machine del spec; do
      for a in $(arms "$p"); do
        # shellcheck disable=SC2046
        cargo xtask eval run "$p" --set "$set" --arm "$a" --base-only --seeds 0..9 --resume \
          $(sample_flags "$p" "$set")
      done
    done
  done
  ;;
list)
  python3 -I eval/report3c.py --stage1
  ;;
replay)
  [ -f eval/triage3c.json ] || { echo "triage first: eval/triage3c.json"; exit 1; }
  for p in "${PAIRS[@]}"; do
    last=49; [ "$p" = multipaxos ] && last=29
    spec_ids=$(stage3_flags "$p" spec | awk '{print $2}' | paste -sd, -)
    if [ -n "$spec_ids" ]; then
      python3 -I eval/corpus3c.py "$(file "$p")" --spec-mutants "$spec_ids"
    fi
    for set in machine del spec; do
      flags=$(stage3_flags "$p" "$set")
      [ -n "$flags" ] || continue
      # d60 first: it replays the families and corpora; the other arms read its killers.
      for a in $(arms "$p"); do
        # shellcheck disable=SC2086
        cargo xtask eval run "$p" --set "$set" --arm "$a" --seeds "0..$last" --resume $flags
      done
    done
  done
  ;;
report)
  python3 -I eval/report3c.py
  ;;
*)
  sed -n '2,15p' "$0"
  exit 2
  ;;
esac
