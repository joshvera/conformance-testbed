# Recipes for the scripts under ci/: negated guards (vrai-lang/vrai#418), then the widening lanes of the raft-rs model. `just --list` names them all.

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

# Recipes of the widening lanes of the raft-rs model. `just --list` names them.

# Issue 60: a node that is no member campaigns, a removed leader is proposed to (wide_removed).
# These need SPOCK_BIN, a Vrai spock that reads specs/raftrs/raftrs.spock.

# The controls of the widened instance, and generated.rs against `spock types`.
widen-removed-test:
    cargo test --locked -p raftrs-driver --test removed
    cargo test --locked -p raftrs-driver --test known_bugs removed_
    cargo test --locked -p raftrs-driver --test replay generated_code_is_current -- --exact

# Rewrite crates/drivers/raftrs/src/generated.rs from the spec.
widen-removed-generate:
    "$SPOCK_BIN" types --lang rust --model wide_all specs/raftrs/raftrs.spock > crates/drivers/raftrs/src/generated.rs

# Unaimed walks of wide_removed and what raft-rs does at a removed node's campaign.
widen-removed-walks walks="20" steps="60" seed0="0":
    RAFTRS_WALKS={{walks}} RAFTRS_STEPS={{steps}} RAFTRS_SEED0={{seed0}} \
        cargo test --release --locked -p raftrs-driver --test removed removed_walks_reach_a_removed_campaign -- --ignored --exact --nocapture

# Dispatch the hosted experiment on a branch: controls, unaimed walks, base-vs-head parity.
widen-removed-dispatch branch=`git branch --show-current` walks="400" steps="150":
    gh workflow run findings.yml --ref {{branch}} -f removed=true -f removed_walks={{walks}} -f removed_steps={{steps}}

# Issue 59: the read freshness oracle of wide_read (R-01). These need SPOCK_BIN too.

# The controls (red on R-01, green with a fresh context and after completion) and generated.rs against `spock types`.
widen-read-test:
    cargo test --locked -p raftrs-driver --test read_fresh
    cargo test --locked -p raftrs-driver --test read_fresh -- --ignored --exact r01_is_red_for_the_unique_context_invariant_through_y r01_without_y_is_red_for_read_commit_alone fresh_context_is_green reuse_after_completion_is_green
    cargo test --locked -p raftrs-driver --features test-drop-stale-echo --test read_fresh -- --ignored --exact r01_red_control_catches_a_driver_that_drops_the_stale_echo
    cargo test --locked -p raftrs-driver --test replay generated_code_is_current -- --exact

# The driver's own ledger over generated walks of wide_read, with the read-up weights; prints the walks to the first violation.
widen-read-walks walks="200":
    SPOCK_WALK_ARGS="$(jq -r .walk_args eval/raftrs/dispatch.json | sed -E 's/--weight (read|propose_cc)=[0-9]+ ?//g') --weight read=10 --weight propose_cc=0 --weight deliver_echo=20" RAFTRS_WALKS={{walks}} \
        cargo test --release --locked -p raftrs-driver --test read_fresh generated_walks_hit_the_oracle -- --ignored --exact --nocapture

# Dispatch the hosted experiment on a branch: controls, strict walks, ledger walks, base-vs-head parity.
widen-read-dispatch branch=`git branch --show-current` walks="100" ledger="3000":
    gh workflow run findings.yml --ref {{branch}} -f read_fresh=true -f read_walks={{walks}} -f read_ledger_walks={{ledger}}

# Issue 56 recipes: ci/durable_cut.sh, against SPOCK_BIN (a Vrai spock that reads
# specs/raftrs/raftrs.spock; see the script's header).

# The merge gate (MERGING.md).
gate:
    ci/gate.sh

# The aimed R-02 walk, its green control and the crash-free apply-limit control on wide_persist.
durable-cut-controls:
    ci/durable_cut.sh controls

# Unaimed wide_persist walks and what they reach.
durable-cut-reach walks="100" seed0="0" floor="0":
    ci/durable_cut.sh reach {{walks}} {{seed0}} {{floor}}

# Every raft-rs model's state count at `base` and here.
durable-cut-parity base="bc2a995e87296ff27f823bbc5e394ac22eb97329" budget="20000":
    ci/durable_cut.sh parity {{base}} {{budget}}

# Dispatch the hosted durable-cut job on a branch.
durable-cut-dispatch walks="200" branch=`git branch --show-current`:
    gh workflow run findings.yml -R {{repo}} --ref {{branch}} -f durable_cut=true -f durable_walks={{walks}}
