use std::process::{Command, Output};

use serde_json::Value;

fn run(args: &[&str]) -> Output {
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

fn assert_json_keys(value: &Value, expected: &[&str]) {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("JSON document is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys.as_slice(), expected);
}

#[test]
fn info_prints_version_sha256_and_date_as_markdown() {
    let output = run(&["info"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    assert_eq!(
        stdout(&output),
        "- `msrust` version: `0.1.0`\n\
         - Guidelines SHA-256: `a21a5df273fdb921ff9ecedb94adade529d044a1253a14824d7cde21d62a0de2`\n\
         - Guidelines date: `2026-11-30`\n"
    );
}

#[test]
fn info_json_has_version_sha256_and_date_fields() {
    let output = run(&["info", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    assert_json_keys(
        &document,
        &["guidelines_date", "guidelines_sha256", "version"],
    );
    assert_eq!(document["version"], "0.1.0");
    assert_eq!(
        document["guidelines_sha256"],
        "a21a5df273fdb921ff9ecedb94adade529d044a1253a14824d7cde21d62a0de2"
    );
    assert_eq!(document["guidelines_date"], "2026-11-30");
}

#[test]
fn info_license_prints_the_microsoft_mit_license() {
    let output = run(&["info", "--license"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(text.starts_with("MIT License\n\nCopyright (c) Microsoft Corporation.\n"));
    assert!(text.contains("Permission is hereby granted, free of charge"));
    assert!(text.contains("THE SOFTWARE IS PROVIDED \"AS IS\""));
    assert!(text.ends_with("SOFTWARE.\n"));
    assert!(!text.contains('\u{1b}'));
}

#[test]
fn info_license_and_json_are_mutually_exclusive() {
    let output = run(&["info", "--license", "--json"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert!(error.contains("cannot be used with"), "stderr: {error}");
}

#[test]
fn json_before_info_license_is_a_usage_error() {
    let output = run(&["--json", "info", "--license"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert!(error.contains("cannot be used with"), "stderr: {error}");
}

#[test]
fn json_before_info_license_prints_info_usage() {
    let output = run(&["--json", "info", "--license"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert!(
        error.contains("Usage: msrust info [OPTIONS]\n"),
        "stderr: {error}"
    );
    assert!(
        !error.contains("Usage: msrust [OPTIONS] <COMMAND>"),
        "stderr: {error}"
    );
}

#[test]
fn info_help_gives_an_example_without_color() {
    let output = run(&["info", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(text.contains("Print the tool version and embedded guidelines metadata"));
    assert!(text.contains("Example:\n  msrust info --json"));
    assert!(!text.contains('\u{1b}'));
}
