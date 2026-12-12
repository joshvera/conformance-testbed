# Use an absolute path to the effects-capable Spock (Vrai 9053281).
spock := env("SPOCK_BIN", "spock")

redb-evict-search:
    cd specs/redb && "{{spock}}" check --workers 8 --no-cache --model cert --json redb.spock

# Every successful abort from init should leave exactly the initial state.
redb-evict-aborts:
    #!/usr/bin/env bash
    set -euo pipefail
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cp specs/redb/store.spock "$work/"
    sed 's/next = State::next;/next = State::abort_only;/; /impl State {/a\
        action abort_only(self) -> State { self.abort(0, 0, 15) }
    ' specs/redb/redb.spock > "$work/redb.spock"
    cd "$work"
    "{{spock}}" check --workers 2 --no-cache --model cert --max-distinct 1 --json redb.spock

# Check the actual failed refinement as well as Spock's expected-failure grade.
redb-evict-controls:
    #!/usr/bin/env bash
    set -euo pipefail
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    cp -R specs/redb "$work/model"
    cd "$work/model"
    check() {
        "{{spock}}" check --workers 2 --no-cache --json "$@" | tee "$work/report.json"
        jq -es 'length == 1 and (.[0] | .passed and .outcome.kind == "step_property"
            and .outcome.name == "refines store::main via State::as_store")' "$work/report.json" >/dev/null
    }
    check --root . breaks/torn.spock
    cp redb.spock "$work/original"
    for fault in check-skips-pages evict-overwrites-primary; do
        cp "$work/original" redb.spock
        git apply "breaks/$fault.patch"
        check --model "break_${fault//-/_}" redb.spock
    done

# Exercise the shared Reorder handler with the redb CI fault corpus.
redb-evict-replay:
    cargo test --release --locked -p redb-driver --test replay --no-run
    SPOCK_BIN="{{spock}}" python3 eval/redb/check_faults.py --jobs 2
