use std::process::Command;

#[test]
fn binary_prints_corpus_counts_and_exits_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_msrust"))
        .output()
        .expect("failed to execute msrust binary");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let line = stdout
        .strip_suffix('\n')
        .expect("stdout ends with a newline");
    assert!(!line.contains('\n'), "stdout has one line");
    let (sections, guidelines) = line
        .split_once(" sections, ")
        .expect("stdout has the '<N> sections, <M> guidelines' format");
    let guidelines = guidelines
        .strip_suffix(" guidelines")
        .expect("stdout has the '<N> sections, <M> guidelines' format");
    let sections: usize = sections.parse().expect("section count is a number");
    let guidelines: usize = guidelines.parse().expect("guideline count is a number");
    assert!(sections > 0, "section count must be positive");
    assert!(guidelines > 0, "guideline count must be positive");
}
