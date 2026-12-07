//! The evidence program's hook (`cargo xtask eval`). Ignored: xtask runs it.

mod common;

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    common::eval();
}
