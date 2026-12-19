use std::process::Command;

#[test]
fn binary_runs_and_exits_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_ms-rust-cli"))
        .output()
        .expect("failed to execute ms-rust-cli binary");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "ms-rust-cli"
    );
}
