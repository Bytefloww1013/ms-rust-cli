use std::io::{BufRead, BufReader};
use std::process::{Command, Output, Stdio};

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
        .expect("JSON entry is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys.as_slice(), expected);
}

fn show_suggestions(query: &str) -> Vec<String> {
    let output = run(&["show", query]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    stderr(&output)
        .lines()
        .find_map(|line| line.strip_prefix("closest ids or topics: "))
        .expect("stderr lists closest ids or topics")
        .split(", ")
        .map(str::to_owned)
        .collect()
}

#[test]
fn topics_lists_every_section_with_zero_counts() {
    let output = run(&["topics"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let expected = "\
- `ai-guidelines`: AI Guidelines (5 guidelines)
- `application-guidelines`: Application Guidelines (3 guidelines)
- `correctness-guidelines`: Correctness Guidelines (7 guidelines)
- `documentation`: Documentation (4 guidelines)
- `ffi-guidelines`: FFI Guidelines (3 guidelines)
- `library-guidelines`: Library Guidelines (0 guidelines)
- `macros-guidelines`: Macros Guidelines (8 guidelines)
- `performance-guidelines`: Performance Guidelines (11 guidelines)
- `project-guidelines`: Project Guidelines (5 guidelines)
- `safety`: Safety (0 guidelines)
- `universal-guidelines`: Universal Guidelines (11 guidelines)
- `libraries-building-guidelines`: Libraries / Building Guidelines (3 guidelines)
- `libraries-interoperability-guidelines`: Libraries / Interoperability Guidelines (7 guidelines)
- `libraries-resilience-guidelines`: Libraries / Resilience Guidelines (9 guidelines)
- `libraries-ux-guidelines`: Libraries / UX Guidelines (14 guidelines)
";
    assert_eq!(stdout(&output), expected);
}

#[test]
fn topics_json_has_slug_title_count() {
    let output = run(&["topics", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    let entries = document.as_array().expect("JSON output is an array");
    assert_eq!(entries.len(), 15);
    for entry in entries {
        assert_json_keys(entry, &["count", "slug", "title"]);
        assert_ne!(entry["slug"].as_str().expect("slug is a string"), "");
        assert_ne!(entry["title"].as_str().expect("title is a string"), "");
        assert!(entry["count"].as_u64().is_some());
    }

    let safety = entries
        .iter()
        .find(|entry| entry["slug"] == "safety")
        .expect("safety section exists");
    assert_eq!(safety["title"], "Safety");
    assert_eq!(safety["count"], 0);

    let library = entries
        .iter()
        .find(|entry| entry["slug"] == "library-guidelines")
        .expect("library section exists");
    assert_eq!(library["title"], "Library Guidelines");
    assert_eq!(library["count"], 0);

    let ux = entries
        .iter()
        .find(|entry| entry["slug"] == "libraries-ux-guidelines")
        .expect("UX section exists");
    assert_eq!(ux["title"], "Libraries / UX Guidelines");
    assert_eq!(ux["count"], 14);
}

#[test]
fn list_lists_every_guideline_with_id_title_and_why() {
    let output = run(&["list"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(!text.contains('\u{1b}'));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 90);
    assert!(lines.iter().all(|line| line.starts_with("- `M-")));
    assert!(text.contains(
        "- `M-APP-ERROR` Applications may use Anyhow or derivatives: simple application-level error handling."
    ));
    assert!(text.contains(
        "- `M-DESIGN-FOR-AI` Design with AI use in mind: maximum utility from agents working in your codebase."
    ));
}

#[test]
fn list_topic_limits_output_to_one_section() {
    let output = run(&["list", "--topic", "universal"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert_eq!(text.lines().count(), 11);
    assert!(text.contains(
        "- `M-DOCUMENTED-MAGIC` Magic values are documented: maintainability and safe refactoring."
    ));
    assert!(!text.contains("M-APP-ERROR"));
}

#[test]
fn list_topic_json_has_stable_fields() {
    let output = run(&["list", "--topic", "universal", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    let entries = document.as_array().expect("JSON output is an array");
    assert_eq!(entries.len(), 11);
    for entry in entries {
        assert_json_keys(entry, &["id", "section", "title", "why"]);
        assert_eq!(entry["section"], "universal-guidelines");
        for field in ["id", "title", "section", "why"] {
            let value = entry[field].as_str().expect("field is a string");
            assert!(!value.is_empty(), "{field} is empty");
        }
    }

    let documented = entries
        .iter()
        .find(|entry| entry["id"] == "M-DOCUMENTED-MAGIC")
        .expect("known guideline is present");
    assert_eq!(documented["title"], "Magic values are documented");
    assert_eq!(documented["section"], "universal-guidelines");
    assert_eq!(documented["why"], "maintainability and safe refactoring.");
}

#[test]
fn show_guideline_prints_title_id_why_and_body() {
    let output = run(&["show", "M-APP-ERROR"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(!text.contains('\u{1b}'));
    assert!(text.starts_with(
        "## Applications may use Anyhow or derivatives (M-APP-ERROR) { #M-APP-ERROR }\n\n"
    ));
    assert!(text.contains("<why>simple application-level error handling.</why>"));
    assert!(text.contains(
        "Applications, and crates in your own repository exclusively used from your application, may use"
    ));
    assert!(text.contains("```rust,ignore\nuse ohno::AppError;"));
}

#[test]
fn show_unknown_id_exits_one_and_suggests_existing_id() {
    let output = run(&["show", "M-NOPE"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");

    let error = stderr(&output);
    assert!(error.contains("guideline or topic not found: M-NOPE"));
    assert!(error.contains("M-NOPE"));
    assert!(error.contains("closest ids or topics:"));
    assert!(error.contains("M-OOBE"), "stderr: {error}");
}

#[test]
fn show_suggestions_rank_prefix_and_topic_suffix_matches() {
    assert_eq!(
        show_suggestions("libraries"),
        [
            "libraries-ux-guidelines",
            "libraries-building-guidelines",
            "libraries-resilience-guidelines",
            "libraries-interoperability-guidelines",
            "library-guidelines",
        ]
    );
    let safety = show_suggestions("safety-guidelines");
    assert_eq!(safety.first().map(String::as_str), Some("safety"));
}

#[test]
fn show_typo_suggests_exact_id_first() {
    let suggested = show_suggestions("M-APP-EROR");
    assert_eq!(suggested.first().map(String::as_str), Some("M-APP-ERROR"));
}

#[test]
fn list_unknown_topic_exits_one_and_suggests_slug() {
    let output = run(&["list", "--topic", "universal-guides"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");

    let error = stderr(&output);
    assert!(error.contains("topic not found: universal-guides"));
    assert!(error.contains("closest topics:"));
    assert!(error.contains("universal-guidelines"), "stderr: {error}");
}

#[test]
fn list_unknown_id_as_topic_suggests_only_topic_slugs() {
    let output = run(&["list", "--topic", "M-APP-ERROR"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");

    let error = stderr(&output);
    assert!(
        error.starts_with("topic not found: M-APP-ERROR\n"),
        "stderr: {error}"
    );
    assert!(!error.contains("ids or topics"), "stderr: {error}");
    let suggested: Vec<&str> = error
        .lines()
        .find_map(|line| line.strip_prefix("closest topics: "))
        .expect("stderr lists closest topics")
        .split(", ")
        .collect();
    assert_ne!(suggested.len(), 0);
    let topic_slugs: Vec<String> = ms_rust_cli::corpus::corpus()
        .sections()
        .iter()
        .map(ms_rust_cli::corpus::Section::slug)
        .collect();
    for suggestion in &suggested {
        assert!(
            topic_slugs.iter().any(|slug| slug == suggestion),
            "suggestion is not a topic slug: {suggestion}"
        );
    }
    assert!(!suggested.contains(&"M-APP-ERROR"));
}

#[test]
fn show_accepts_topics_slugs_and_several_arguments() {
    let output = run(&[
        "show",
        "M-APP-ERROR",
        "universal",
        "libraries-ux-guidelines",
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    let app = text
        .find("## Applications may use Anyhow or derivatives (M-APP-ERROR)")
        .expect("application guideline is printed");
    let universal = text
        .find("## Magic values are documented (M-DOCUMENTED-MAGIC)")
        .expect("universal section is printed");
    let ux = text
        .find("## Functions are `async` over returning a Future (M-ASYNC-FN)")
        .expect("UX section is printed");
    assert!(app < universal);
    assert!(universal < ux);
    assert!(text.contains("(M-ERRORS-CANONICAL-STRUCTS)"));
    assert!(!text.contains("(M-MIMALLOC-APPS)"));

    let case_output = run(&["show", "Libraries-UX"]);
    assert_eq!(case_output.status.code(), Some(0));
    let case_text = stdout(&case_output);
    assert_eq!(case_text.matches("\n## ").count(), 13);
    assert!(case_text.starts_with("## Functions are `async` over returning a Future (M-ASYNC-FN)"));
}

#[test]
fn show_json_has_stable_fields() {
    let output = run(&["show", "M-APP-ERROR", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    let entries = document.as_array().expect("JSON output is an array");
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_json_keys(entry, &["body", "id", "section", "title", "version", "why"]);
    assert_eq!(entry["id"], "M-APP-ERROR");
    assert_eq!(entry["title"], "Applications may use Anyhow or derivatives");
    assert_eq!(entry["section"], "application-guidelines");
    assert_eq!(entry["why"], "simple application-level error handling.");
    assert_eq!(entry["version"], Value::Null);
    let body = entry["body"].as_str().expect("body is a string");
    assert!(body.starts_with("> Note, this guideline is primarily a relaxation"));
    assert!(body.contains("```rust,ignore\nuse ohno::AppError;"));

    let topic_output = run(&["show", "universal", "--json"]);
    assert_eq!(topic_output.status.code(), Some(0));
    let topic_document: Value =
        serde_json::from_str(&stdout(&topic_output)).expect("stdout is one JSON document");
    let topic_entries = topic_document.as_array().expect("JSON output is an array");
    assert_eq!(topic_entries.len(), 11);
    assert!(
        topic_entries
            .iter()
            .all(|item| item["section"] == "universal-guidelines")
    );
}

#[test]
fn help_says_the_tool_is_unofficial() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    assert!(
        stdout(&output)
            .contains("Unofficial tool: Microsoft did not write it and does not endorse it."),
        "help misses the unofficial notice"
    );
}

#[test]
fn help_states_what_each_command_returns_and_gives_example() {
    let cases: &[(&[&str], &str, &str)] = &[
        (
            &["--help"],
            "Print Microsoft Pragmatic Rust Guidelines as Markdown or JSON.",
            "Example:\n  msrust show M-APP-ERROR",
        ),
        (
            &["topics", "--help"],
            "List every section with its slug, title, and guideline count",
            "Example:\n  msrust topics --json",
        ),
        (
            &["list", "--help"],
            "List guidelines with their id, title, and why text",
            "Example:\n  msrust list --topic universal",
        ),
        (
            &["show", "--help"],
            "Print the full Markdown of guidelines or sections",
            "Example:\n  msrust show M-APP-ERROR",
        ),
    ];

    for (args, returns, example) in cases {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "args: {args:?}");
        assert!(stderr(&output).is_empty(), "args: {args:?}");
        let text = stdout(&output);
        assert!(
            text.contains(returns),
            "help for {args:?} misses the return text:\n{text}"
        );
        assert!(
            text.contains(example),
            "help for {args:?} misses the example:\n{text}"
        );
        assert!(
            !text.contains('\u{1b}'),
            "help has color codes for {args:?}"
        );
    }
}

#[test]
fn no_subcommand_prints_help_and_exits_two() {
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert!(
        error.contains("Usage: msrust [OPTIONS] <COMMAND>"),
        "stderr: {error}"
    );
    assert!(error.contains("Example:\n  msrust show M-APP-ERROR"));
}

#[test]
fn empty_sections_keep_stdout_empty_and_note_stderr() {
    for (args, note) in [
        (&["show", "safety"][..], "no guidelines in topic safety\n"),
        (
            &["list", "--topic", "library"][..],
            "no guidelines in topic library\n",
        ),
        (
            &["list", "--topic", "safety"][..],
            "no guidelines in topic safety\n",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "args: {args:?}");
        assert_eq!(stdout(&output), "", "args: {args:?}");
        assert_eq!(stderr(&output), note, "args: {args:?}");
    }

    for args in [
        &["show", "safety", "--json"][..],
        &["list", "--topic", "library", "--json"][..],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "args: {args:?}");
        assert_eq!(stdout(&output), "[]\n", "args: {args:?}");
        assert_eq!(stderr(&output), "", "args: {args:?}");
    }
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

#[test]
fn usage_errors_exit_two_and_write_stderr() {
    let cases: &[&[&str]] = &[&["show"], &["bogus"], &["list", "--bogus"]];
    for args in cases {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "args: {args:?}");
        assert_eq!(stdout(&output), "", "args: {args:?}");
        let error = stderr(&output);
        assert_ne!(error, "", "args: {args:?}");
        assert!(
            !error.contains('\u{1b}'),
            "color code in stderr for {args:?}"
        );
    }
}
