#!/usr/bin/env bash
# The quick check before merging into `main` (see MERGING.md): every driver's replay
# tests except the slow ones, against $SPOCK_BIN. About 1 to 2 minutes warm.
#
#     SPOCK_BIN=../spock/target/release/spock ci/gate.sh
#
# Left out here and run nightly on the Mac (ci/nightly.sh): Multi-Paxos probes under
# strict mode (~5 min), write witnesses (~2 min, ~3 more at three ballots) and value
# witnesses (~2 min; `--cover values` is leaving the trunk), Lossy's
# every-refusal-every-arm test (~1.5 min), the ignored shrink tests, and every mutant table.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${SPOCK_BIN:?set SPOCK_BIN to a spock build from joshvera/spock test-generation}"
export SPOCK_BIN

start=$(date +%s)
step() { printf '\n== %s (%ss)\n' "$1" "$(( $(date +%s) - start ))"; }

step "testbed: all drivers but Multi-Paxos, Lossy, redb and raft-rs"
# redb's and raft-rs's models are Vrai effect models: spock test-generation has no effects, so
# it can't read specs/redb/redb.spock or specs/raftrs/raftrs.spock. Their replay tests need a
# Vrai spock (joshvera/vrai spock/). The vendored raft-rs crates' own tests still run.
cargo test --locked --workspace --exclude multipaxos-driver --exclude lossy-driver \
  --exclude redb-driver --exclude raftrs-driver

step "testbed: Multi-Paxos without the slow tiers"
# --skip matches substrings: the second also skips ..._at_three_ballots.
cargo test --locked -p multipaxos-driver -- \
  --skip every_guard_witness_conforms_strictly_under_probes \
  --skip every_write_witness_conforms_strictly \
  --skip every_value_witness_conforms_strictly

step "testbed: Lossy without every_refusal_gets_every_arm"
cargo test --locked -p lossy-driver -- --skip every_refusal_gets_every_arm

step "testbed gate passed"
