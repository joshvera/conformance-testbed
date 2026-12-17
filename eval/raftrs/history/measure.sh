#!/usr/bin/env bash
set -euo pipefail
out=target/history
src=eval/raftrs/history
test -z "${RAFTRS_PROBE:-}${RAFTRS_CHALLENGE:-}${RAFTRS_UNIQUE_CTX:-}${SPOCK_WALK_ARGS:-}"
git rev-parse HEAD > "$out/testbed.rev"
cp bin/vrai.rev "$out"
cmp "$src/reads.spock" "$out/reads.spock"
model=hist_bounded
spec="$out/raftrs.spock"
seeds=8
budget=20000000
# Keep the preliminary ordinary search separate from the per-stage allocation.
# The initial uncapped search exhausted a hosted runner before any stage ran.
if [[ "$LANE" == *-small ]]; then
    budget=250000
    LANE=${LANE%-small}
fi
if [[ "$LANE" == *-medium ]]; then
    budget=1000000
    LANE=${LANE%-medium}
fi
case "$LANE" in
    ladder) ;;
    diverse) seeds=64; LANE=ladder ;;
    single) seeds=1; LANE=ladder ;;
    three) seeds=3; LANE=ladder ;;
    tiny) budget=1 ;;
    flat|invariant)
        python3 "$src/baseline.py" "$LANE"
        model=flat_final
        if [[ "$LANE" == invariant ]]; then model=flat_invariant; fi
        budget=$((4 * budget)) ;;
    toy|unique-toy)
        model=m
        spec="$out/toy.spock"
        seeds=24
        budget=25000
        cp bin/history_read_index.spock "$spec"
        if [[ "$LANE" == unique-toy ]]; then
            sed -i 's/self.reuse(c)/self.request(c)/' "$spec"
        fi ;;
    *) exit 2 ;;
esac
sha256sum "$out"/*.spock "$SPOCK_BIN" > "$out/hashes"
args=(check --json --model "$model" --workers 4)
if [[ "$LANE" == invariant ]]; then
    args+=(--max-distinct "$budget")
else
    if [[ "$model" != m ]]; then args+=(--max-distinct 1000); fi
    args+=(--experimental-history-goals --cover history --history-seeds "$seeds" --history-stage-max-distinct "$budget" --cases "$out/generated")
fi
printf '%q ' "$SPOCK_BIN" "${args[@]}" "$spec" > "$out/command"
cat "$out/command"; echo
rc=0
/usr/bin/time -v -o "$out/resources" timeout 320m "$SPOCK_BIN" "${args[@]}" "$spec" > "$out/search.json" 2>"$out/search.err" || rc=$?
echo "$rc" > "$out/search.rc"
cat "$out/resources"; tail -c 1500 "$out/search.err"
if [[ "$LANE" == invariant && "$rc" == 150 ]]; then
    jq -e '.outcome.kind == "error" and .outcome.cause == "budget"' "$out/search.json"
else
    [[ "$rc" == 0 || "$rc" == 20 || ( "$LANE" == invariant && "$rc" == 12 ) ]]
fi
jq -e '{outcome,distinct,depth,history:[.coverage.history[]? | {goal,status,searched_depth,distinct,projected_distinct,stages}]}' "$out/search.json"
if [[ "$LANE" == invariant ]]; then exit 0; fi
if [[ "$LANE" == tiny ]]; then
    test "$rc" = 20
    jq -e '.coverage.history[0].status == "budget_exhausted"' "$out/search.json"
    test -d "$out/generated"
    test -z "$(find "$out/generated" -name '*.json' ! -name goals.json -print -quit)"
    exit 0
fi
export RAFTRS_CASES="$PWD/$out/generated"
"$SPOCK_BIN" cases check "$RAFTRS_CASES" 2>&1 | tee "$out/check.log"
if [[ "$model" == m ]]; then exit 0; fi
if ! find "$RAFTRS_CASES" -name '*.json' ! -name goals.json | grep -q .; then
    test "$rc" = 20
    exit 0
fi
export HISTORY_OUT="$PWD/$out/cases"
mkdir -p "$HISTORY_OUT"
replay() {
    cargo test --locked -p raftrs-driver --test blind -- --ignored --exact history::history_observations --nocapture
    python3 -u "$src/controls.py" "$RAFTRS_CASES"
}
replay 2>&1 | tee "$out/replay.log"
if [[ "$LANE" == ladder ]]; then
    export RAFTRS_UNIQUE_CTX=1 HISTORY_OUT="$PWD/$out/unique"
    mkdir -p "$HISTORY_OUT"
    replay 2>&1 | tee "$out/unique.log"
fi
