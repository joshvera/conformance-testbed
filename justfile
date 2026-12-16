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
