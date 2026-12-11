# Merging into `main`

Before merging, run the quick gate against a spock build from joshvera/spock
`test-generation`:

    SPOCK_BIN=../spock/target/release/spock ci/gate.sh

The Gate workflow (`.github/workflows/gate.yml`) runs it on every pull request; its `required`
job is the check the main ruleset requires.

About 1 to 2 minutes warm. It runs every driver's replay tests except redb's, whose model
needs a Vrai spock (joshvera/vrai), and the slow ones:
Multi-Paxos's probes under strict mode (~5 min), its write witnesses (~2 min, ~3 more
at three ballots) and value witnesses (~2 min), and Lossy's `every_refusal_gets_every_arm` (~1.5 min).

Those and the Multi-Paxos mutant table run nightly in the spock fork's CI (its
`testbeds.yml` long jobs; see its `MERGING.md`), which also runs this gate and the Paxos
mutant table on every push to `test-generation`. Run a slow tier yourself only when your change
touches it, for example `cargo test -p multipaxos-driver` after changing the Multi-Paxos
driver, or `cargo xtask mutants <protocol>` after changing a mutant (then update the
spock fork's `.github/testbeds/<protocol>.expected` too).

A change under `specs/` or `eval/targets/specs/` also runs the `breaks` workflow
(`ci/breaks.py --originals`): every property a model states must hold on that model and
fail on a committed breaking model under the spec's `breaks/` (a patch or a model of its
own). A new property needs a new break; a patch that no longer applies fails the check.
Locally, with spock built from joshvera/vrai at the workflow's `SPOCK_REF`:

    SPOCK_BIN=../vrai/spock/target/release/spock ci/breaks.py

No QuePaxa: the `quepaxa` branch stays unmerged and unbuilt until its storage and speed
improve a lot (Josh, Dec 6).
