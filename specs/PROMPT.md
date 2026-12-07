# Implementation prompt (the whole prompt each implementing agent receives)

Implement `specs/NAME/NAME.spock` in Rust as `crates/consensus/src/MODULE.rs`, with exactly
the API in API_FILE. Read only those two files. Write it once. Make it compile and add the
unit tests you think it needs in the same file; run `cargo test -p consensus MODULE::`.
Edit only that file. Do not commit.
