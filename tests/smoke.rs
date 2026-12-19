use std::process::Command;

use ms_rust_cli::corpus::corpus;

#[test]
fn binary_prints_corpus_counts_and_exits_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_msrust"))
        .output()
        .expect("failed to execute msrust binary");
    assert!(output.status.success());
    let parsed = corpus();
    let expected = format!(
        "{} sections, {} guidelines\n",
        parsed.sections().len(),
        parsed.guidelines().count()
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
}
