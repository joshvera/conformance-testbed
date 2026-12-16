# Recipes of the widening lanes of the raft-rs model. `just --list` names them.

# Issue 60: a node that is no member campaigns, a removed leader is proposed to (wide_removed).
# These need SPOCK_BIN, a Vrai spock that reads specs/raftrs/raftrs.spock.

# The controls of the widened instance, and generated.rs against `spock types`.
widen-removed-test:
    cargo test --locked -p raftrs-driver --test removed
    cargo test --locked -p raftrs-driver --test replay generated_code_is_current -- --exact

# Rewrite crates/drivers/raftrs/src/generated.rs from the spec.
widen-removed-generate:
    "$SPOCK_BIN" types --lang rust --model wide_all specs/raftrs/raftrs.spock > crates/drivers/raftrs/src/generated.rs

# Unaimed walks of wide_removed and what raft-rs does at a removed node's campaign.
widen-removed-walks walks="20" steps="60" seed0="0":
    RAFTRS_WALKS={{walks}} RAFTRS_STEPS={{steps}} RAFTRS_SEED0={{seed0}} \
        cargo test --release --locked -p raftrs-driver --test removed removed_walks_reach_a_removed_campaign -- --ignored --exact --nocapture

# Dispatch the hosted experiment on a branch: controls, unaimed walks, base-vs-head parity.
widen-removed-dispatch branch=`git branch --show-current` walks="400" steps="100":
    gh workflow run findings.yml --ref {{branch}} -f removed=true -f removed_walks={{walks}} -f removed_steps={{steps}}
