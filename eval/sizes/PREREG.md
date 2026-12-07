# Model sizes and the writes witness at the walk model (pre-registered)

Committed before any change below is built or run. Nothing above the line changes after a
result is seen; amendments go below it, dated, with the reason. Base: conformance-testbed
1967f33 (3c branch), raft-vote-testbed ad24383, spock 19890ce (3c's freeze).

Context: research/reports/Coverage criteria vs Spock families.md and its Fable review. The
review's points this design answers: a model-size matrix is a default-walk policy (3c question
A), not a family; the four quorum mutants were picked post hoc; the split budget must be priced;
lowest-vote-wins is a walk miss that the writes witness may kill.

## Experiment W: writes witnesses on the walk model

- Generate `spock check --cover writes --json` on Paxos `three_ballots` (3c's walk model; 3c
  generated families on `three_acceptors`). Replay every reached goal's witness strictly, every
  input probed, against the clean implementation and against `paxos-seeded-lowest-vote-wins`.
- Walks: W60 (eval/weights/paxos.json), 60 steps, strict, probes, on `three_ballots`, seeds
  0 to 99, 10 walks each (1,000 walks), against the same mutant.
- **Prediction:** at least one witness kills it; the clean implementation passes every witness;
  walks kill it in at most 10 of 1,000 walks.
- Reported: generation and replay seconds, and how many W60 walks fit in that time.
- Also replayed (reported only): the same witnesses against every viable Paxos machine and
  deletion mutant; any that 3c's W60 base runs miss on some seed are listed.

## Experiment M: walks spread over model sizes

Instances (no symmetry; same MAX_BALLOT / MAX_TERM / MAX_LOG as the shipped walk model,
except Paxos size 1 which stays 3c's `one_acceptor_walk`):

- Paxos acceptors: 1 (`one_acceptor_walk`, shipped), 2 (`two_acceptors_walk`, new), 3
  (`three_ballots`, shipped), 4 (`four_acceptors_walk`, new). Quorums: every majority.
- Raft vote servers: 1, 2, 3 (`three`, shipped), 4, 5 (new). Quorums: every majority.

Drivers read the acceptor or server set from the model's initial state (already so); probes
are restricted to the instance's acceptors or servers. The generated types gain `a4` and `s4`,
`s5`; a shipped instance's probe list must be unchanged (checked before any mutant runs).

Runs: every viable machine and deletion mutant of Paxos and Raft vote frozen for 3c. For each
instance: W60 (the target's 3c weights; `paxos1.json` for size 1), 60 steps, strict, every
input probed, seeds 0 to 9, 10 walks per seed; record the first failing walk per
(mutant, instance, seed).

Arms, computed from those runs (a seed kills when some instance fails within its share):

- **Shipped:** Paxos 10 walks at size 1 and 10 at size 3 (3c's pair rule); Raft 10 at size 3.
- **Matrix, equal walks:** Paxos 5 walks at each of 4 sizes; Raft 2 at each of 5 sizes.

Decision (adopt the matrix as a default-walk candidate for 3c-A-style review) iff all three:

1. It kills at least 3 of paxos-019, raft-052, raft-077, raft-078 on at least 5 of 10 seeds
   each. Disclosed: these were picked from triage notes that name the killing sizes, so this
   checks the triage, not the rule.
2. No regression: no mutant the shipped arm kills on at least 5 of 10 seeds falls under 5 in
   the matrix.
3. Seed-kills summed over all mutants are at least the shipped arm's.

Reported also: mutants the matrix kills on some seed and the shipped arm on none (beyond the
four); per-instance clean-walk failures (fixed before mutants run, as an amendment); mean
per-walk seconds per instance, and whether the matrix's time per seed exceeds 1.5x shipped.

Not tested here: a fresh quorum target nobody has triaged (Multi-Paxos walks take about 200 s
each). Experiment M's new-kill list is the only untriaged evidence it gives.

---
