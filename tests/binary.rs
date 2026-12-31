use std::io::{BufRead, BufReader};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

fn binary(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_msrust"))
        .args(args)
        .output()
        .expect("failed to execute msrust binary")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr is UTF-8")
}

#[test]
fn binary_runs_commands_and_reports_exit_codes() {
    let output = binary(&["topics", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");
    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    assert_eq!(
        document.as_array().map(Vec::len),
        Some(15),
        "expected all sections"
    );

    let missing = binary(&["show", "M-NOPE"]);
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(stdout(&missing), "");
    let error = stderr(&missing);
    assert!(error.contains("guideline or topic not found: M-NOPE"));
    assert!(error.contains("closest ids or topics:"));

    let note = binary(&["show", "safety"]);
    assert_eq!(note.status.code(), Some(0));
    assert_eq!(stdout(&note), "");
    assert_eq!(stderr(&note), "no guidelines in topic safety\n");
}

#[test]
fn binary_help_and_usage_errors_come_from_clap() {
    let help = binary(&["--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert_eq!(stderr(&help), "");
    let text = stdout(&help);
    assert!(text.contains("Unofficial tool: Microsoft did not write it and does not endorse it."));
    assert!(text.contains("Usage: msrust [OPTIONS] <COMMAND>"));
    assert!(!text.contains('\u{1b}'));

    let none = binary(&[]);
    assert_eq!(none.status.code(), Some(2));
    assert_eq!(stdout(&none), "");
    assert!(stderr(&none).contains("Usage: msrust [OPTIONS] <COMMAND>"));

    let bogus = binary(&["bogus"]);
    assert_eq!(bogus.status.code(), Some(2));
    assert_eq!(stdout(&bogus), "");
    assert!(stderr(&bogus).contains("unrecognized subcommand"));

    let conflict = binary(&["--json", "info", "--license"]);
    assert_eq!(conflict.status.code(), Some(2));
    assert_eq!(stdout(&conflict), "");
    assert_eq!(
        stderr(&conflict),
        "error: the argument '--license' cannot be used with '--json'\n\n\
         Usage: msrust info [OPTIONS]\n\n\
         For more information, try '--help'.\n"
    );
}

#[test]
fn closed_stdout_pipe_exits_successfully() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_msrust"))
        .args([
            "show",
            "universal",
            "performance",
            "libraries-ux",
            "libraries-resilience",
            "libraries-interoperability",
            "macros",
            "correctness",
            "project",
            "ai",
            "documentation",
            "application",
            "ffi",
            "libraries-building",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn msrust binary");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).expect("reads first line");
    assert!(line.starts_with("## "), "first line: {line}");
    drop(reader);

    let output = child.wait_with_output().expect("waits for msrust binary");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");
}
