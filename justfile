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
    gh workflow run findings.yml --ref {{branch}} -f "widen_local=read n={{walks}} ledger={{ledger}}"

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

# Local messages with no entry or several (issue 57, R-03). The local recipes need SPOCK_BIN, a
# Vrai spock that reads the migrated model (the ref pinned in findings.yml's widen-spock job).

# The aimed R-03 schedule: red on the vendored build (the panic), green with the drop.
widen-local-msg-controls:
    cargo test -p raftrs-driver --features test-local-msg --test known_bugs -- --ignored --nocapture --test-threads 1 r03 empty_proposal
    cargo test -p raftrs-driver --features test-local-msg,test-drop-empty-read-index,test-drop-empty-propose --test known_bugs -- --ignored --nocapture --test-threads 1 r03 empty_proposal

# Generated walks of wide_local with every input probed: pinned aborts (read or empty proposal), fixed passes; features for fixed: test-drop-empty-read-index,test-drop-empty-propose.
widen-local-msg-walks walks="20" features="":
    SPOCK_WALK_ARGS="$(jq -r .walk_args eval/raftrs/dispatch.json)" RAFTRS_MODEL=wide_local RAFTRS_WALKS={{walks}} RAFTRS_STEPS=60 \
        cargo test --release -p raftrs-driver {{ if features != "" { "--features " + features } else { "" } }} --test replay walks_conform_strictly_under_probes -- --exact --nocapture

# Every model but wide_local and wide_all checks and walks as it did at base (default: main before the widening).
widen-local-msg-parity base="d6d3c8bf" models="" budget="300000" seeds="10":
    rm -rf target/widen-parity && mkdir -p target/widen-parity/base target/widen-parity/head
    git show {{base}}:specs/raftrs/raftrs.spock > target/widen-parity/base/raftrs.spock
    git show {{base}}:specs/raftrs/raftrs_commit.spock > target/widen-parity/base/raftrs_commit.spock
    cp specs/raftrs/raftrs.spock specs/raftrs/raftrs_commit.spock target/widen-parity/head/
    python3 ci/widen_parity.py --spock "$SPOCK_BIN" --base target/widen-parity/base --head target/widen-parity/head --models "{{models}}" --budget {{budget}} --seeds {{seeds}}

# Dispatch the hosted jobs on a branch: what is a comma list of controls, walks, parity.
widen-local-msg-dispatch what="controls,walks,parity" branch=`git branch --show-current`:
    gh workflow run findings.yml -R {{repo}} --ref {{branch}} -f widen_local={{what}}

# F0027 freeze. Materialize only the experimental specs, without running any cases.
history-specs:
    #!/usr/bin/env bash
    set -euo pipefail
    src=eval/raftrs/history
    out=target/history
    mkdir -p "$out"
    cp "$src/reads.spock" specs/raftrs/raftrs_commit.spock "$out/"
    patch --posix -s -f -F 0 -o "$out/raftrs.spock" specs/raftrs/raftrs.spock < "$src/raftrs.patch"
    patch --posix -s -f -F 0 -o "$out/ready.spock" eval/raftrs/known-bugs/ready.spock < "$src/ready.patch"
    patch --posix -s -f -F 0 -o "$out/ready_wide.spock" eval/raftrs/blind/ready_wide.spock < "$src/ready.patch"

history-observations: history-specs
    HISTORY_OUT="$PWD/target/history" cargo test --locked -p raftrs-driver --test known_bugs -- --ignored --exact r01_delayed_echo r01_reuse_after_completion --nocapture
    HISTORY_OUT="$PWD/target/history" cargo test --locked -p raftrs-driver --test blind -- --ignored --exact history::history_observations --nocapture
    HISTORY_OUT="$PWD/target/history" RAFTRS_UNIQUE_CTX=1 cargo test --locked -p raftrs-driver --test blind -- --ignored --exact history::history_observations --nocapture
    cargo test --locked -p raftrs-driver --test blind history::history_rejects

history-models: history-specs
    #!/usr/bin/env bash
    set -euo pipefail
    src=eval/raftrs/history
    out=target/history
    patch --posix -s -f -F 0 "$out/raftrs.spock" < "$src/raftrs-events.patch"
    patch --posix -s -f -F 0 "$out/ready.spock" < "$src/ready-events.patch"
    sed 's/const INDEX_LIMIT = 3;/const INDEX_LIMIT = 255;/' "$src/ready-events.patch" | patch --posix -s -f -F 0 "$out/ready_wide.spock"

history-controls: history-models
    python3 -u eval/raftrs/history/controls.py

# Replay a checked all-taken history suite without running discovery.
history-cases: history-models
    "$SPOCK_BIN" cases check "$RAFTRS_CASES"
    mkdir -p target/history/cases
    HISTORY_OUT="$PWD/target/history/cases" cargo test --locked -p raftrs-driver --test blind -- --ignored --exact history::history_observations --nocapture
    python3 -u eval/raftrs/history/controls.py "$RAFTRS_CASES"

# Replay the same recorded Ready streams with only one comparison changed per copy.
history-mutations:
    python3 eval/raftrs/history/mutations.py

# Snapshot with delayed apply (issue 58, R-08's input space): the hosted jobs of findings.yml.
# `kinds` is a comma list of aimed, walks, parity, gap.
snapshot-apply kinds branch=`git branch --show-current`:
    gh workflow run findings.yml -R {{repo}} --ref {{branch}} -f snapshot_apply={{kinds}}

snapshot-apply-aimed branch=`git branch --show-current`:
    just snapshot-apply aimed {{branch}}

snapshot-apply-walks branch=`git branch --show-current`:
    just snapshot-apply walks {{branch}}

snapshot-apply-parity branch=`git branch --show-current`:
    just snapshot-apply parity {{branch}}

# Local, no Spock needed beyond SPOCK_BIN: the aimed schedules and a few unprobed walks.
snapshot-apply-local:
    cargo test -p raftrs-driver --test known_bugs -- --ignored --nocapture --test-threads 1 r08_campaign_between_snapshot_persistence_and_apply r08_campaign_after_the_snapshot_is_applied snapshot_supersedes_the_unapplied_conf_change restart_with_an_unapplied_snapshot_applies_up_to_it pending_snapshot_request_is_resent_on_a_heartbeat_response
    RAFTRS_PROBES=0 RAFTRS_WALKS=20 cargo test -p raftrs-driver --test snapshot_apply -- --nocapture

# Preserve the historical walk weights, swarm, seed schedule and case pins.
history-historical:
    gh workflow run findings.yml --ref codex/history-m5 -f blind="$(jq -r 'keys | join(",")' eval/raftrs/blind/techniques.json),cases,seek,historical" -f blind_budget=80000000

history-evaluate lanes='["ladder","flat","invariant","tiny","toy","unique-toy"]':
    gh workflow run history-m5.yml --ref codex/history-m5 -f lanes='{{lanes}}'

history-measure: history-models
    bash eval/raftrs/history/measure.sh

history-shared:
    gh workflow run findings.yml --ref codex/history-m5 -f blind="$(jq -r 'keys | join(",")' eval/raftrs/blind/techniques.json),cases,historical,shared" -f blind_budget=80000000

history-legacy-search:
    bash eval/raftrs/history/legacy.sh
