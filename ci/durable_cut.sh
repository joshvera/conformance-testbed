#!/usr/bin/env bash
# Issue 56: the raft-rs model's durable cut (wide_persist's `crash`), against $SPOCK_BIN, a
# Spock that reads the effect-syntax model (vrai-lang/vrai). The legacy-pinned jobs never run it.
#
#     ci/durable_cut.sh controls           the aimed R-02 walk (red), its control (green) and the
#       crash-free lowered-limit control (green; red on the pre-56 model)
#     ci/durable_cut.sh reach WALKS [SEED0] [FLOOR]  unaimed wide_persist walks: what they
#       reach, checked; fails if fewer than FLOOR walks restart with applied above the commit
#     ci/durable_cut.sh parity BASE BUDGET   state counts of every model at BASE and here
set -euo pipefail
cd "$(dirname "$0")/.."
: "${SPOCK_BIN:?set SPOCK_BIN to a spock that reads specs/raftrs/raftrs.spock}"
export SPOCK_BIN SPOCK_VM=1

# The dispatch weights, with the persisting instance's own inputs.
walk_args() {
  echo "$(jq -r .walk_args eval/raftrs/dispatch.json) --weight persist=4 --weight set_apply_limit=2 --weight crash=2"
}

case "${1:-}" in
  controls)
    cargo test --release --locked -p raftrs-driver --test known_bugs r02 -- \
      --ignored --nocapture --test-threads 1
    ;;
  reach)
    SPOCK_WALK_ARGS="$(walk_args)" RAFTRS_MODEL=wide_persist RAFTRS_WALKS="${2:-100}" \
      RAFTRS_SEED0="${3:-0}" RAFTRS_REACH_FLOOR="${4:-0}" cargo test --release --locked -p raftrs-driver --test replay \
      walks_reach_crash_states -- --exact --ignored --nocapture
    ;;
  parity)
    base="${2:?the base commit}"
    budget="${3:?the --max-distinct of the budgeted searches}"
    dir=$(mktemp -d)
    mkdir -p "$dir/base"
    git fetch --no-tags --depth=1 origin "$base" 2> /dev/null || true
    for f in raftrs.spock raftrs_commit.spock; do
      git show "$base:specs/raftrs/$f" > "$dir/base/$f"
    done
    bad=0
    for model in $(sed -n 's/^model \([a-z0-9_]*\) {$/\1/p' specs/raftrs/raftrs.spock); do
      if ! grep -q "^model $model {$" "$dir/base/raftrs.spock"; then
        echo "PARITY $model new (not in the base)"
        continue
      fi
      # The certified models search to the end; the rest stop at the budget.
      args=(--max-distinct "$budget")
      case "$model" in cert3 | cert3_small) args=() ;; esac
      for side in base head; do
        spec=specs/raftrs/raftrs.spock
        [ "$side" = base ] && spec="$dir/base/raftrs.spock"
        set +e
        timeout 30m "$SPOCK_BIN" check --model "$model" ${args[@]+"${args[@]}"} --json "$spec" \
          > "$dir/$side-$model.json" 2> /dev/null
        echo "exit $?" > "$dir/$side-$model.rc"
        set -e
        { python3 eval/raftrs/parity.py search "$dir/$side-$model.json"
          jq -c '{by_depth: .distinct_by_depth}' "$dir/$side-$model.json" 2> /dev/null || echo '{}'
          cat "$dir/$side-$model.rc"; } > "$dir/$side-$model.txt"
      done
      if cmp -s "$dir/base-$model.txt" "$dir/head-$model.txt"; then
        verdict=same
      elif [ "$model" = wide_persist ]; then
        # Only wide_persist gains states (crash). At a budget of 20000 its search stops near
        # depth 8, short of a leader with a lowered apply limit or a crash that loses a write
        # it applied, so its parity covers the shallow states only; the r02 controls cover
        # those, and `same` there says nothing about them.
        verdict=widened
      else
        verdict=DIFFERENT
        bad=1
      fi
      echo "PARITY $model $verdict base $(paste -sd' ' "$dir/base-$model.txt") head $(paste -sd' ' "$dir/head-$model.txt")"
    done
    exit "$bad"
    ;;
  *)
    sed -n '2,8p' "$0"
    exit 2
    ;;
esac
