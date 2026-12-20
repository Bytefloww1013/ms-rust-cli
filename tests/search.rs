use std::process::{Command, Output};

use ms_rust_cli::corpus::corpus;
use ms_rust_cli::search::{SearchOptions, search};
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

fn hit_ids(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_prefix("- `"))
        .filter_map(|rest| rest.split_once('`').map(|(id, _)| id))
        .collect()
}

#[test]
fn ranking_puts_unsafe_in_the_top_three_with_literal_order() {
    let hits = search(corpus(), "unsafe", &SearchOptions::default());
    let top: Vec<&str> = hits
        .iter()
        .take(3)
        .map(|hit| hit.guideline.id.as_str())
        .collect();
    assert_eq!(top, ["M-UNSAFE", "M-UNSAFE-IMPLIES-UB", "M-UNSOUND"]);
    assert_eq!(
        hits.first().map(|hit| hit.guideline.id.as_str()),
        Some("M-UNSAFE")
    );
}

#[test]
fn ranking_finds_app_error_for_error_handling_application() {
    let hits = search(
        corpus(),
        "error handling application",
        &SearchOptions::default(),
    );
    let top: Vec<&str> = hits
        .iter()
        .take(3)
        .map(|hit| hit.guideline.id.as_str())
        .collect();
    assert_eq!(
        top,
        ["M-APP-ERROR", "M-ERRORS-CANONICAL-STRUCTS", "M-FROM-ERROR"]
    );
}

#[test]
fn realistic_queries_rank_the_named_guideline_in_the_top_three() {
    let cases = [
        ("logging", "M-LOG-STRUCTURED"),
        ("builder", "M-INIT-BUILDER"),
        ("global state", "M-AVOID-STATICS"),
        ("mock", "M-MOCKABLE-SYSCALLS"),
        ("feature flags", "M-FEATURES-ADDITIVE"),
    ];
    for (query, expected) in cases {
        let hits = search(corpus(), query, &SearchOptions::default());
        let top: Vec<&str> = hits
            .iter()
            .take(3)
            .map(|hit| hit.guideline.id.as_str())
            .collect();
        assert!(
            top.contains(&expected),
            "query {query:?}: expected {expected} in top three, got {top:?}"
        );
    }
}

#[test]
fn plural_panics_has_the_same_first_hit_as_panic() {
    let plural = search(corpus(), "panics", &SearchOptions::default());
    let singular = search(corpus(), "panic", &SearchOptions::default());
    assert_eq!(
        plural.first().map(|hit| hit.guideline.id.as_str()),
        Some("M-PANIC-ON-BUG")
    );
    assert_eq!(
        plural.first().map(|hit| hit.guideline.id.as_str()),
        singular.first().map(|hit| hit.guideline.id.as_str())
    );
}

#[test]
fn exact_id_query_word_ranks_first_with_or_without_prefix() {
    for query in ["M-APP-ERROR", "m-app-error", "app-error"] {
        let hits = search(corpus(), query, &SearchOptions::default());
        assert_eq!(
            hits.first().map(|hit| hit.guideline.id.as_str()),
            Some("M-APP-ERROR"),
            "query: {query}"
        );
    }
    for query in ["M-UNSAFE", "m-unsafe", "unsafe"] {
        let hits = search(corpus(), query, &SearchOptions::default());
        assert_eq!(
            hits.first().map(|hit| hit.guideline.id.as_str()),
            Some("M-UNSAFE"),
            "query: {query}"
        );
    }
}

#[test]
fn exact_id_priority_does_not_change_relevance_score() {
    let exact = search(corpus(), "M-APP-ERROR", &SearchOptions::default());
    assert_eq!(
        exact.first().map(|hit| hit.guideline.id.as_str()),
        Some("M-APP-ERROR")
    );
    let plain = search(corpus(), "app error", &SearchOptions::default());
    let exact_score = exact
        .iter()
        .find(|hit| hit.guideline.id.as_str() == "M-APP-ERROR")
        .map(|hit| hit.score);
    let plain_score = plain
        .iter()
        .find(|hit| hit.guideline.id.as_str() == "M-APP-ERROR")
        .map(|hit| hit.score);
    assert_eq!(exact_score, plain_score);
}

#[test]
fn bare_id_words_do_not_pin_multiword_queries() {
    let hits = search(
        corpus(),
        "unsafe ffi translates business logic",
        &SearchOptions::default(),
    );
    assert_eq!(
        hits.first().map(|hit| hit.guideline.id.as_str()),
        Some("M-FFI-TRANSLATES")
    );
}

#[test]
fn search_blank_topic_matches_no_sections() {
    for topic in ["", "   "] {
        let hits = search(
            corpus(),
            "unsafe",
            &SearchOptions {
                limit: 10,
                topic: Some(topic.to_owned()),
            },
        );
        assert!(hits.is_empty(), "topic {topic:?} matched guidelines");
    }
}

#[test]
fn search_options_limit_zero_returns_no_hits() {
    let hits = search(
        corpus(),
        "unsafe",
        &SearchOptions {
            limit: 0,
            topic: None,
        },
    );
    assert_eq!(hits, Vec::new());
}

#[test]
fn search_command_limit_zero_is_a_usage_error() {
    for args in [
        &["search", "--limit", "0", "unsafe"][..],
        &["search", "--limit", "0", "--json", "unsafe"][..],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(stdout(&output), "");
        let error = stderr(&output);
        assert!(error.contains("--limit"), "stderr: {error}");
        assert!(error.contains('0'), "stderr: {error}");
    }
}

#[test]
fn search_options_limit_and_topic_scope_results() {
    let limited = search(
        corpus(),
        "unsafe",
        &SearchOptions {
            limit: 2,
            topic: None,
        },
    );
    assert_eq!(limited.len(), 2);

    let topic = search(
        corpus(),
        "error handling application",
        &SearchOptions {
            limit: 10,
            topic: Some("libraries-ux-guidelines".to_owned()),
        },
    );
    let ids: Vec<&str> = topic.iter().map(|hit| hit.guideline.id.as_str()).collect();
    assert_eq!(ids.first().copied(), Some("M-ERRORS-CANONICAL-STRUCTS"));
    assert!(
        topic
            .iter()
            .all(|hit| hit.guideline.section == "Libraries / UX Guidelines")
    );
}

#[test]
fn unknown_query_words_are_ignored_unless_none_match() {
    assert_eq!(
        search(corpus(), "zzzzqqqq", &SearchOptions::default()),
        Vec::new()
    );
    assert_eq!(
        search(corpus(), "the of", &SearchOptions::default()),
        Vec::new()
    );

    let hits = search(corpus(), "unsafe zzzzqqqq", &SearchOptions::default());
    assert_eq!(
        hits.first().map(|hit| hit.guideline.id.as_str()),
        Some("M-UNSAFE")
    );
}

#[test]
fn search_command_prints_markdown_summary_lines_best_first() {
    let output = run(&["search", "unsafe"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(!text.contains('\u{1b}'));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some(
            "- `M-UNSAFE` Unsafe needs reason, should be avoided: memory safety and a minimal attack surface. (correctness-guidelines)"
        )
    );
    assert_eq!(
        hit_ids(&text),
        [
            "M-UNSAFE",
            "M-UNSAFE-IMPLIES-UB",
            "M-UNSOUND",
            "M-FFI-TRANSLATES",
            "M-ESCAPE-HATCHES",
            "M-STATIC-VERIFICATION",
            "M-CANONICAL-DOCS",
            "M-MOCKABLE-SYSCALLS"
        ]
    );
}

#[test]
fn search_command_finds_app_error_for_error_handling_application() {
    let output = run(&["search", "error", "handling", "application"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    let top = hit_ids(&text).into_iter().take(3).collect::<Vec<_>>();
    assert_eq!(
        top,
        ["M-APP-ERROR", "M-ERRORS-CANONICAL-STRUCTS", "M-FROM-ERROR"]
    );
}

#[test]
fn search_command_panics_and_panic_print_the_same_first_hit() {
    let plural = run(&["search", "panics"]);
    let singular = run(&["search", "panic"]);
    assert_eq!(plural.status.code(), Some(0));
    assert_eq!(singular.status.code(), Some(0));
    let plural_first = stdout(&plural).lines().next().map(str::to_owned);
    let singular_first = stdout(&singular).lines().next().map(str::to_owned);
    assert_eq!(plural_first, singular_first);
    assert!(
        plural_first
            .as_deref()
            .is_some_and(|line| line.starts_with("- `M-PANIC-ON-BUG`")),
        "first line: {plural_first:?}"
    );
}

#[test]
fn search_command_treats_alias_like_its_plural() {
    let singular = run(&["search", "alias"]);
    let plural = run(&["search", "aliases"]);
    assert_eq!(singular.status.code(), Some(0));
    assert_eq!(plural.status.code(), Some(0));
    assert_eq!(stderr(&singular), "");
    assert_eq!(stderr(&plural), "");
    assert_ne!(stdout(&singular), "", "query alias matched nothing");
    assert_eq!(stdout(&singular), stdout(&plural));
}

#[test]
fn search_command_treats_panicking_like_panic() {
    let base = run(&["search", "panic"]);
    let gerund = run(&["search", "panicking"]);
    assert_eq!(base.status.code(), Some(0));
    assert_eq!(gerund.status.code(), Some(0));
    assert_eq!(stderr(&base), "");
    assert_eq!(stderr(&gerund), "");
    assert_ne!(stdout(&base), "", "query panic matched nothing");
    assert_eq!(stdout(&base), stdout(&gerund));
}

#[test]
fn search_command_no_hit_exits_one_with_one_stderr_line() {
    let output = run(&["search", "zzzzqqqq"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert_eq!(error, "no guidelines match: zzzzqqqq\n");
}

#[test]
fn search_command_json_limit_has_at_most_three_hits_with_stable_fields() {
    let output = run(&["search", "unsafe", "--json", "--limit", "3"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    let entries = document.as_array().expect("JSON output is an array");
    assert_eq!(entries.len(), 3);
    for entry in entries {
        assert_json_keys(entry, &["id", "score", "section", "title", "why"]);
        assert!(entry["score"].as_f64().is_some(), "score is numeric");
    }
    assert_eq!(entries[0]["id"], "M-UNSAFE");
    assert_eq!(
        entries[0]["title"],
        "Unsafe needs reason, should be avoided"
    );
    assert_eq!(
        entries[0]["why"],
        "memory safety and a minimal attack surface."
    );
    assert_eq!(entries[0]["section"], "correctness-guidelines");
    let scores: Vec<f64> = entries
        .iter()
        .map(|entry| entry["score"].as_f64().expect("numeric score"))
        .collect();
    assert!(
        scores
            .windows(2)
            .all(|pair| pair[0].total_cmp(&pair[1]).is_ge())
    );
}

#[test]
fn search_command_json_full_adds_body() {
    let output = run(&["search", "unsafe", "--json", "--full", "--limit", "1"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    let entries = document.as_array().expect("JSON output is an array");
    assert_eq!(entries.len(), 1);
    assert_json_keys(
        &entries[0],
        &["body", "id", "score", "section", "title", "why"],
    );
    assert_eq!(entries[0]["id"], "M-UNSAFE");
    let body = entries[0]["body"].as_str().expect("body is a string");
    assert!(body.starts_with("You must have a valid reason to use `unsafe`."));
    assert!(body.contains("- [ ] It must pass [Miri](https://github.com/rust-lang/miri)"));
}

#[test]
fn search_command_full_prints_full_markdown_after_summary_line() {
    let output = run(&["search", "unsafe", "--full", "--limit", "1"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    let expected = "\
- `M-UNSAFE` Unsafe needs reason, should be avoided: memory safety and a minimal attack surface. (correctness-guidelines)

## Unsafe needs reason, should be avoided (M-UNSAFE) { #M-UNSAFE }

<why>memory safety and a minimal attack surface.</why>

You must have a valid reason to use `unsafe`.";
    assert!(text.starts_with(expected), "search --full output:\n{text}");
    assert!(text.contains("- [ ] It must pass [Miri](https://github.com/rust-lang/miri)"));
    assert!(
        text.ends_with("[\"Adversarial code\"](https://cheats.rs/#adversarial-code)\n"),
        "search --full output:\n{text}"
    );
}

#[test]
fn search_command_default_limit_caps_at_ten_and_explicit_limit_caps_hits() {
    let default_output = run(&["search", "rust"]);
    assert_eq!(default_output.status.code(), Some(0));
    assert_eq!(stdout(&default_output).lines().count(), 10);

    let limited = run(&["search", "rust", "--limit", "3"]);
    assert_eq!(limited.status.code(), Some(0));
    assert_eq!(stdout(&limited).lines().count(), 3);
}

#[test]
fn search_command_topic_limits_hits_to_one_section() {
    let output = run(&["search", "code", "--topic", "universal", "--limit", "3"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert_eq!(
        hit_ids(&text),
        ["M-SHORT-NAMES", "M-STATIC-VERIFICATION", "M-WEASEL-WORDS"]
    );
    assert!(
        text.lines()
            .all(|line| line.ends_with("(universal-guidelines)"))
    );
}

#[test]
fn search_command_unknown_topic_exits_one_with_suggestions() {
    let output = run(&["search", "code", "--topic", "universal-guides"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");

    let error = stderr(&output);
    assert!(error.contains("topic not found: universal-guides"));
    assert!(error.contains("closest topics:"));
    assert!(error.contains("universal-guidelines"), "stderr: {error}");
}

#[test]
fn search_help_lists_options_and_example() {
    let output = run(&["search", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");
    let text = stdout(&output);
    assert!(text.contains("Rank guidelines by relevance to a query"));
    assert!(text.contains("Example:\n  msrust search unsafe --limit 3"));
    for option in ["--json", "--limit <N>", "--topic <SLUG>", "--full"] {
        assert!(text.contains(option), "help misses {option}:\n{text}");
    }
    assert!(!text.contains('\u{1b}'));
}
