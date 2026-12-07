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
#   mutants      mutant sets at the freeze's parent (cargo-mutants, del-freeze, spec-freeze, sampling)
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
if [ "$ADDENDUM" = 1 ]; then
  PAIRS=()
  for p in hints-v3 sweep defrag ckpt admit placement; do
    # A target dropped after the freeze (eval/dropped18.json) takes no further stage.
    python3 -I -c 'import json, os, sys; d = json.load(open("eval/dropped18.json")) if os.path.exists("eval/dropped18.json") else {}; sys.exit(sys.argv[1].replace("-", "_") in d)' "$p" && PAIRS+=("$p")
  done
fi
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
# Item 18: drop a target (a clean false alarm after the freeze, or a second crash).
drop() {
  python3 -I -c 'import json, os, sys; p = "eval/dropped18.json"; d = json.load(open(p)) if os.path.exists(p) else {}; d[sys.argv[1]] = sys.argv[2]; open(p, "w").write(json.dumps(d, indent=1, sort_keys=True) + "\n")' "$1" "$2"
  echo "dropped $1: $2"
}
# Whether a measure output holds a false alarm on the clean implementation.
alarm_in() {
  python3 -I -c 'import json, sys
recs = [json.loads(l) for l in open(sys.argv[1]) if l.strip()] if __import__("os").path.exists(sys.argv[1]) else []
sys.exit(0 if any((r.get("kind") in ("witness", "walk") and r["result"]["outcome"] != "pass") or (r.get("kind") == "family" and "error" in r) for r in recs) else 1)' "$1"
}
# One clean step after the freeze: its first output is final. An alarm drops the target; a
# crash is rerun once, and a second crash (or an alarm then) drops it.
clean_step() {
  local f=$1 out=$2; shift 2
  "$@" && return 0
  if alarm_in "$out"; then drop "$f" "clean false alarm: $*"; return 1; fi
  echo "crashed; rerunning once: $*" >&2
  "$@" && return 0
  if alarm_in "$out"; then drop "$f" "clean false alarm: $*"; else drop "$f" "second crash: $*"; fi
  return 1
}
committed() { git ls-files --error-unmatch "$1" >/dev/null 2>&1 && git diff --quiet HEAD -- "$1"; }

if [ "$ADDENDUM" = 1 ]; then
  stage=${1:-}
  # Refusals first (each has a negative fixture in eval/check18.py), then the freeze check.
  refuse() { echo "refused: $*"; exit 3; }
  case "$stage" in
  clean)
    todo=0
    for p in "${PAIRS[@]}"; do
      [ -e "eval/clean18/$(file "$p").json" ] || todo=1
    done
    [ "$todo" = 1 ] || refuse "every eval/clean18/T.json exists: the admission test runs once per target" ;;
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
  if [ "$stage" = clean ] || [ "$stage" = mutants ]; then
    python3 -I eval/check18.py --pre
  elif [ -n "$stage" ]; then
    python3 -I eval/check18.py
  fi
  case "$stage" in
  mutants)
    # Item 18, Freeze: mutant sets made at the freeze's parent commit (item 3), and a pool of
    # more than 30 ids sampled as item 2 does (30 per pool, "3c:" prefix) into eval/mutants/T-3c.json.
    for p in "${PAIRS[@]}"; do
      f=$(file "$p")
      [ -e "eval/mutants/$f.json" ] && refuse "eval/mutants/$f.json exists"
      cargo xtask eval freeze "$p"
      cargo xtask eval del-freeze "$p"
      cargo xtask eval spec-freeze "$p"
      python3 -I - "$f" <<'EOF'
import json, sys
from pathlib import Path
f, root = sys.argv[1], Path("eval/mutants")
def fnv1a64(s):
    h = 0xCBF29CE484222325
    for b in s.encode():
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h
def mix(z):
    m = 0xFFFFFFFFFFFFFFFF
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & m
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & m
    return z ^ (z >> 31)
def ids(name, keep):
    path = root / name
    return [m["id"] for m in json.loads(path.read_text())["mutants"] if keep(m)] if path.exists() else []
impl = ids(f"{f}.json", lambda m: m["viable"]) + ids(f"{f}-del.json", lambda m: m["viable"])
spec = ids(f"{f}-spec.json", lambda m: m.get("genre") in ("wrong", "same-counts"))
if len(impl) > 30 or len(spec) > 30:
    pick = lambda pool: sorted(sorted(pool, key=lambda i: mix(fnv1a64("3c:" + i)))[:30])
    out = {"rule": "eval/RULE.md item 18 (item 2's sampling)", "implementation_pool": len(impl),
           "spec_pool": len(spec), "implementation": pick(impl), "spec": pick(spec)}
    (root / f"{f}-3c.json").write_text(json.dumps(out, indent=1) + "\n")
print(f, "implementation", len(impl), "spec", len(spec))
EOF
    done
    exit 0
    ;;
  clean)
    mkdir -p eval/clean18
    # Targets in parallel (one process each; the admission test is not timed).
    for p in "${PAIRS[@]}"; do (
      f=$(file "$p")
      if [ -e "eval/clean18/$f.json" ]; then echo "$f: admission test done; not rerun"; exit 0; fi
      for a in d60 d300 w60 s60; do
        cargo xtask eval measure "$p" --arm "$a" --first-seed 0 --seeds 50 || true
        suffix=""; [ "$a" = d60 ] || suffix="-$a"
        mv "eval/measure/$f$suffix.jsonl" "eval/clean18/$f$suffix.jsonl"
      done
      rm -rf "eval/witnesses/$f"
      python3 -I eval/clean18.py "$f"
    ) & done
    wait
    exit 0
    ;;
  measure)
    for p in "${PAIRS[@]}"; do
      f=$(file "$p")
      ok=1
      for a in d60 d300 w60 s60; do
        suffix=""; [ "$a" = d60 ] || suffix="-$a"
        clean_step "$f" "eval/measure/$f$suffix.jsonl" \
          cargo xtask eval measure "$p" --arm "$a" --first-seed 1000 --seeds 20 || { ok=0; break; }
      done
      [ "$ok" = 1 ] || continue
      clean_step "$f" /dev/null python3 -I eval/corpus3c.py "$f" || continue
      clean_step "$f" "eval/measure/$f-replay.jsonl" cargo xtask eval replay-time "$p" --repeat 5 || continue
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
    sed -n '2,27p' "$0"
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
