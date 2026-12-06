# Merging into `main`

Before merging, run the quick gate against a spock build from joshvera/spock
`test-generation`:

    SPOCK_BIN=../spock/target/release/spock ci/gate.sh

About 1 to 2 minutes warm. It runs every driver's replay tests except the slow ones:
Multi-Paxos's probes under strict mode (~5 min) and its write witnesses (~2 min, ~3 more
at three ballots), and Lossy's `every_refusal_gets_every_arm` (~1.5 min).

Those, the ignored shrink tests' callers, and every mutant table run nightly on Josh's Mac
from the spock fork's `ci/nightly.sh` (see its `MERGING.md`); results in
`~/github/nightly/logs/latest/summary.md`. Run a slow tier yourself only when your change
touches it, for example `cargo test -p multipaxos-driver` after changing the Multi-Paxos
driver, or `cargo xtask mutants <protocol>` after changing a mutant (then update the
spock fork's `.github/testbeds/<protocol>.expected` too).

No QuePaxa: the `quepaxa` branch stays unmerged and unbuilt until its storage and speed
improve a lot (Josh, Dec 6).
