# Negated-guard recipes (vrai-lang/vrai#418). `just --list` names them.

repo := "joshvera/conformance-testbed"

# The python tests of the recipes' fail-closed checks.
negated-guards-ci-test:
    python3 ci/test_negated_guards.py

# Local tests that need no negated-guards spock: verdict table, standing, case form.
negated-guards-test:
    cargo test -p raftrs-driver --features test-removed-campaign --test blind
    just negated-guards-ci-test

# Local controls: need SPOCK_BIN and MONITOR_BIN, a Vrai spock with --experimental-negated-guards.
negated-guards-controls-local:
    cargo test -p membership-driver -- --ignored --nocapture
    cargo test -p harness --test session enabledness
    cargo test -p raftrs-driver --features test-removed-campaign --test blind -- --ignored --exact control_r01 control_r07 control_r01_green control_r01_high control_learner control_violation_before_divergence --nocapture

# Dispatch a hosted recipe on a branch: ng is a comma list of controls, known-answer, baselines, perf.
negated-guards-dispatch ng branch=`git branch --show-current`:
    gh workflow run findings.yml -R {{repo}} --ref {{branch}} -f ng={{ng}}

negated-guards-controls branch=`git branch --show-current`:
    just negated-guards-dispatch controls {{branch}}

negated-guards-raftrs branch=`git branch --show-current`:
    just negated-guards-dispatch known-answer {{branch}}

negated-guards-baselines branch=`git branch --show-current`:
    just negated-guards-dispatch baselines {{branch}}

negated-guards-perf branch=`git branch --show-current`:
    just negated-guards-dispatch perf {{branch}}

# Parity of the effect migration against the pre-migration model on Spock 9053281b.
negated-guards-parity new_ref branch=`git branch --show-current`:
    gh workflow run findings.yml -R {{repo}} --ref {{branch}} -f parity=true -f parity_new_ref={{new_ref}}

# Local messages with no entry or several (issue 57, R-03). The local recipes need SPOCK_BIN, a
# Vrai spock that reads the migrated model (findings.yml's widen_spock_ref).

# The aimed R-03 schedule: red on the vendored build (the panic), green with the drop.
widen-local-msg-controls:
    cargo test -p raftrs-driver --features test-local-msg --test known_bugs -- --ignored --nocapture --test-threads 1 r03 empty_proposal
    cargo test -p raftrs-driver --features test-local-msg,test-drop-empty-read-index,test-drop-empty-propose --test known_bugs -- --ignored --nocapture --test-threads 1 r03 empty_proposal

# Generated walks of wide_local with every input probed: pinned aborts (read or empty proposal), fixed passes; features for fixed: test-drop-empty-read-index,test-drop-empty-propose.
widen-local-msg-walks walks="20" features="":
    SPOCK_WALK_ARGS="$(jq -r .walk_args eval/raftrs/dispatch.json)" RAFTRS_MODEL=wide_local RAFTRS_WALKS={{walks}} RAFTRS_STEPS=60 \
        cargo test --release -p raftrs-driver {{ if features != "" { "--features " + features } else { "" } }} --test replay walks_conform_strictly_under_probes -- --exact --nocapture

# Every model but wide_local and wide_all checks and walks as it did at base (default: main before the widening).
widen-local-msg-parity base="a71dd5f5ad44869878ab7277ffe7171fa0e50642" models="" budget="300000" seeds="10":
    rm -rf target/widen-parity && mkdir -p target/widen-parity/base target/widen-parity/head
    git show {{base}}:specs/raftrs/raftrs.spock > target/widen-parity/base/raftrs.spock
    git show {{base}}:specs/raftrs/raftrs_commit.spock > target/widen-parity/base/raftrs_commit.spock
    cp specs/raftrs/raftrs.spock specs/raftrs/raftrs_commit.spock target/widen-parity/head/
    python3 ci/widen_parity.py --spock "$SPOCK_BIN" --base target/widen-parity/base --head target/widen-parity/head --models "{{models}}" --budget {{budget}} --seeds {{seeds}}

# Dispatch the hosted jobs on a branch: what is a comma list of controls, walks, parity.
widen-local-msg-dispatch what="controls,walks,parity" branch=`git branch --show-current`:
    gh workflow run findings.yml -R {{repo}} --ref {{branch}} -f widen_local={{what}}
