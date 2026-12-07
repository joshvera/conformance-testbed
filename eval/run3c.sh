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
#
# The addendum (eval/RULE.md item 18): eval/run3c.sh --addendum STAGE, on the new targets only:
#   clean        admission test (check18.py --pre first): every arm and S60, seeds 0-49, and the
#                families' witnesses on each clean implementation -> eval/clean18/
#   measure      as above, once per target; refuses to overwrite
#   base         stage 1 (refuses until every target's measures, R and replay times are committed)
#   list         eval/stage3_18.json (triage list for the three Fable agents -> eval/triage18.json)
#   sufficiency  eval/sufficiency18.json (needs a committed triage18.json; written once)
#   replay       stage 3, only the families whose Sufficiency is met (refuses before both files)
#   report       eval/report18.md
# Every stage but clean runs the full eval/check18.py first.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${SPOCK_BIN:?set SPOCK_BIN to the spock binary named in the freeze}"
ADDENDUM=0
if [ "${1:-}" = --addendum ]; then
  shift
  ADDENDUM=1
fi
export ADDENDUM
PAIRS=(paxos paxos1 two-phase raft multipaxos)
[ "$ADDENDUM" = 1 ] && PAIRS=(hints-v3 sweep defrag ckpt admit placement)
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
  local f; f=$(file "$p")
  [ "$p" = multipaxos ] || { [ "$ADDENDUM" = 1 ] && [ -e "eval/mutants/$f-3c.json" ]; } || return 0
  python3 -I - "$set" "$f" <<'EOF'
import json, sys
s = json.load(open(f"eval/mutants/{sys.argv[2]}-3c.json"))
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
import os
s = json.load(open("eval/stage3_18.json" if os.environ.get("ADDENDUM") == "1" else "eval/stage3.json"))["runs"].get(sys.argv[1], {}).get(sys.argv[2], [])
for i in s:
    print("--mutant", i)
EOF
}

# A command, rerun once if it crashes (item 18: a second crash drops the target).
once_more() { "$@" || { echo "crashed; rerunning once: $*" >&2; "$@"; }; }
committed() { git ls-files --error-unmatch "$1" >/dev/null 2>&1 && git diff --quiet HEAD -- "$1"; }

if [ "$ADDENDUM" = 1 ]; then
  stage=${1:-}
  # Refusals first (each has a negative fixture in eval/check18.py), then the freeze check.
  refuse() { echo "refused: $*"; exit 3; }
  case "$stage" in
  clean)
    for p in "${PAIRS[@]}"; do
      [ -e "eval/clean18/$(file "$p").json" ] && refuse "eval/clean18/$(file "$p").json exists: the admission test runs once"
    done ;;
  measure)
    for p in "${PAIRS[@]}"; do
      [ -e "eval/measure/$(file "$p").jsonl" ] && refuse "eval/measure/$(file "$p").jsonl exists: measures are final"
    done ;;
  base)
    for p in "${PAIRS[@]}"; do
      f=$(file "$p")
      for x in "measure/$f.jsonl" "measure/$f-d300.jsonl" "measure/$f-w60.jsonl" \
               "measure/$f-s60.jsonl" "measure/$f-replay.jsonl" "corpus/$f.json"; do
        committed "eval/$x" || refuse "stage 1 waits for every target's committed eval/$x"
      done
    done ;;
  sufficiency)
    committed eval/triage18.json || refuse "commit eval/triage18.json first" ;;
  replay)
    committed eval/triage18.json || refuse "commit eval/triage18.json first"
    committed eval/sufficiency18.json || refuse "commit eval/sufficiency18.json first" ;;
  esac
  if [ "$stage" = clean ]; then
    python3 -I eval/check18.py --pre
  elif [ -n "$stage" ]; then
    python3 -I eval/check18.py
  fi
  case "$stage" in
  clean)
    mkdir -p eval/clean18
    for p in "${PAIRS[@]}"; do
      f=$(file "$p")
      for a in d60 d300 w60 s60; do
        cargo xtask eval measure "$p" --arm "$a" --first-seed 0 --seeds 50 || true
        suffix=""; [ "$a" = d60 ] || suffix="-$a"
        mv "eval/measure/$f$suffix.jsonl" "eval/clean18/$f$suffix.jsonl"
      done
      rm -rf "eval/witnesses/$f"
      python3 -I eval/clean18.py "$f"
    done
    exit 0
    ;;
  measure)
    for p in "${PAIRS[@]}"; do
      for a in d60 d300 w60 s60; do
        once_more cargo xtask eval measure "$p" --arm "$a" --first-seed 1000 --seeds 20
      done
      once_more python3 -I eval/corpus3c.py "$(file "$p")"
      once_more cargo xtask eval replay-time "$p" --repeat 5
    done
    exit 0
    ;;
  base)
    ;;
  list)
    python3 -I eval/report3c.py --addendum --stage1
    exit 0
    ;;
  sufficiency)
    python3 -I eval/report3c.py --addendum --sufficiency
    exit 0
    ;;
  replay)
    fams=$(python3 -I -c 'import json; s = json.load(open("eval/sufficiency18.json")); print(" ".join("--family " + f for f, v in sorted(s.items()) if v["assessable"]))')
    if [ -z "$fams" ]; then
      echo "no family's Sufficiency is met: no stage 3"
      exit 0
    fi
    for p in "${PAIRS[@]}"; do
      spec_ids=$(stage3_flags "$p" spec | awk '{print $2}' | paste -sd, -)
      if [ -n "$spec_ids" ]; then
        once_more python3 -I eval/corpus3c.py "$(file "$p")" --spec-mutants "$spec_ids"
      fi
      for set in machine del spec; do
        flags=$(stage3_flags "$p" "$set")
        [ -n "$flags" ] || continue
        for a in $(arms "$p"); do
          # shellcheck disable=SC2086
          once_more cargo xtask eval run "$p" --set "$set" --arm "$a" --seeds 0..49 --resume $flags $fams
        done
      done
    done
    exit 0
    ;;
  report)
    python3 -I eval/report3c.py --addendum
    exit 0
    ;;
  *)
    sed -n '2,26p' "$0"
    exit 2
    ;;
  esac
fi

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
