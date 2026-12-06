# Pinned cases of real bugs

Shrunk failing inputs of bugs found in `consensus::multipaxos`, committed with their fix, as
`harness::pin` writes them: `<kind>.<action>.<signature hash>/<case hash>.json` (the failing
inputs), `.pass.json` (the nearest passing input) and `.read.json` (what tells them apart,
and where the case came from).

`cargo xtask pin multipaxos` walks the model, replays the walks, and pins each bug it finds here,
shrunk with `best`; it never overwrites a file. `pinned_cases_pass` (in `cargo test`)
replays every case and passing input here, and fails while the bug is back.

Seeded mutants don't go here: their pins are evaluation output, except the one golden pin per
mutant in `crates/xtask/golden/`.
