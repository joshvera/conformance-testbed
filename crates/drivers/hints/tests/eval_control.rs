//! The evidence program's hook for the control (`cargo xtask eval`). Ignored: xtask runs it.

mod common;

#[test]
#[ignore = "cargo xtask eval runs it"]
fn eval() {
    common::eval::<consensus::hints_control::Store>();
}
