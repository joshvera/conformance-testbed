#!/usr/bin/env bash
set -euo pipefail
mkdir raw
chmod +x bin/*
export SPOCK_BIN="$PWD/bin/spock" MONITOR_BIN="$PWD/bin/monitor" SPOCK_VM=1
spec=specs/raftrs/raftrs.spock
model=wide_bounded
export RAFTRS_MODEL=wide
case "$LANE" in
    actions|conditions)
        git -C old rev-parse HEAD > raw/spock.rev
        cargo build --locked --release --manifest-path old/Cargo.toml -p spock-cli --bin spock
        cp old/target/release/spock bin/spock ;;
    *) echo 9053281b960eb7ee2c17f5bc47ec2058ce69404a > raw/spock.rev ;;
esac
sha256sum bin/* "$spec" > raw/hashes
case "$LANE" in
    seek) model=seek_stale_read; args=() ;;
    writes|conf-guards)
        model=wide_conf_bounded
        export RAFTRS_MODEL=wide_conf
        args=(--cover "${LANE#conf-}" --cases raw/cases) ;;
    *) args=(--cover "$LANE" --cases raw/cases) ;;
esac
args+=(--model "$model" --max-distinct 4000000 --json "$spec")
printf '%q ' bin/spock check "${args[@]}" > raw/command
rc=0
/usr/bin/time -v -o raw/resources bin/spock check "${args[@]}" >raw/check.json 2>raw/check.err || rc=$?
echo "$rc" > raw/search.rc
tail -c 600 raw/check.err
jq -e '{outcome,distinct,depth}' raw/check.json
if [[ "$LANE" == seek ]]; then
    [[ $rc == 0 || $rc == 12 || $rc == 20 ]] || jq -e '.outcome.cause=="budget"' raw/check.json
    exit 0
fi
[[ $rc == 0 || $rc == 20 ]] || jq -e '.outcome.cause=="budget"' raw/check.json
export RAFTRS_CASES="$PWD/raw/cases" HISTORY_SAMPLE=1
test -n "$(find raw/cases -name '*.json' ! -name goals.json -print -quit)"
bin/spock cases check raw/cases >raw/validation.log 2>&1
bin/blind --ignored --exact blind_cases --nocapture >raw/replay0.log 2>&1
grep '^BLIND-SUMMARY' raw/replay0.log
