# Recipes for the scripts under ci/. Each needs SPOCK_BIN (see the script's header).

# The merge gate (MERGING.md).
gate:
    ci/gate.sh

# Issue 56: the aimed R-02 walk and its green control on wide_persist.
durable-cut-controls:
    ci/durable_cut.sh controls

# Issue 56: unaimed wide_persist walks and what they reach.
durable-cut-reach walks="100" seed0="0":
    ci/durable_cut.sh reach {{walks}} {{seed0}}

# Issue 56: every raft-rs model's state count at `base` and here.
durable-cut-parity base="bc2a995e87296ff27f823bbc5e394ac22eb97329" budget="20000":
    ci/durable_cut.sh parity {{base}} {{budget}}
