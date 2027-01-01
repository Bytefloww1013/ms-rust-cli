use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

mod common;
use common::{run, stderr, stdout};

/// Expected universal baseline guideline ids in upstream order.
const BASELINE_IDS: &[&str] = &[
    "M-DOCUMENTED-MAGIC",
    "M-LINT-OVERRIDE-EXPECT",
    "M-LOG-STRUCTURED",
    "M-PUBLIC-DEBUG",
    "M-PUBLIC-DISPLAY",
    "M-REGULAR-FN",
    "M-SHORT-NAMES",
    "M-SMALLER-CRATES",
    "M-STATIC-VERIFICATION",
    "M-UPSTREAM-GUIDELINES",
    "M-WEASEL-WORDS",
];

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(relative)
}

fn path_arg(path: &Path) -> &str {
    path.to_str().expect("test path is UTF-8")
}

fn json_doc(output: &ms_rust_cli::runner::CliOutcome) -> Value {
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(output));
    assert_eq!(stderr(output), "");
    serde_json::from_str(&stdout(output)).expect("stdout is one JSON document")
}

const LIBRARY_TOPIC_SLUGS: &[&str] = &[
    "libraries-building-guidelines",
    "libraries-interoperability-guidelines",
    "libraries-resilience-guidelines",
    "libraries-ux-guidelines",
];

const DRILL_DOWN_HINT: &str = "Run `msrust show <ID>` to read a guideline in full, or `msrust list --topic <slug>` (or `msrust show <slug>`) for a topic.";

fn selected(doc: &Value) -> &[Value] {
    doc["selected"]
        .as_array()
        .expect("selected is a JSON array")
}

fn topics(doc: &Value) -> &[Value] {
    doc["topics"].as_array().expect("topics is a JSON array")
}

fn baseline(doc: &Value) -> &[Value] {
    doc["baseline"]
        .as_array()
        .expect("baseline is a JSON array")
}

fn ids(entries: &[Value]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry["id"].as_str().expect("id is a string"))
        .collect()
}

fn slugs(entries: &[Value]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry["slug"].as_str().expect("slug is a string"))
        .collect()
}

fn find_entry<'a>(entries: &'a [Value], id: &str) -> &'a Value {
    entries
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing entry {id} in {entries:?}"))
}

fn find_topic<'a>(entries: &'a [Value], slug: &str) -> &'a Value {
    entries
        .iter()
        .find(|entry| entry["slug"].as_str() == Some(slug))
        .unwrap_or_else(|| panic!("missing topic {slug} in {entries:?}"))
}

fn reasons(entry: &Value) -> Vec<&str> {
    entry["reasons"]
        .as_array()
        .expect("reasons is a JSON array")
        .iter()
        .map(|reason| reason.as_str().expect("reason is a string"))
        .collect()
}

fn assert_json_keys(value: &Value, expected: &[&str]) {
    let mut keys: Vec<&str> = value
        .as_object()
        .expect("JSON value is an object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys.as_slice(), expected);
}

fn assert_baseline(doc: &Value) {
    assert_json_keys(doc, &["baseline", "selected", "topics"]);
    let entries = baseline(doc);
    assert_eq!(ids(entries), BASELINE_IDS);
    for entry in entries {
        assert_json_keys(entry, &["id", "section", "title", "why"]);
        assert_eq!(entry["section"].as_str(), Some("universal-guidelines"));
    }
}

fn assert_empty(entries: &[Value]) {
    assert_eq!(entries.len(), 0, "expected empty slice, got: {entries:?}");
}

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("msrust-route-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("creates test directory");
        Self { path }
    }

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let file = self.path.join(relative);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).expect("creates parent directory");
        }
        fs::write(&file, contents).expect("writes test file");
        file
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn unsafe_fixture_routes_to_unsafe_and_soundness_guidelines() {
    let file = fixture("unsafe.rs");
    let output = run(&["route", "--file", path_arg(&file), "--json"]);
    let doc = json_doc(&output);
    assert_baseline(&doc);
    assert_empty(topics(&doc));

    let entries = selected(&doc);
    assert_eq!(
        ids(entries),
        ["M-UNSAFE-IMPLIES-UB", "M-UNSAFE", "M-UNSOUND"]
    );
    for entry in entries {
        assert_json_keys(entry, &["id", "reasons", "section", "title", "why"]);
        let entry_reasons = reasons(entry);
        assert_eq!(entry_reasons.len(), 1);
        assert!(
            entry_reasons[0].contains("unsafe"),
            "reason lacks signal name: {entry_reasons:?}"
        );
    }
    assert_eq!(
        find_entry(entries, "M-UNSAFE")["title"].as_str(),
        Some("Unsafe needs reason, should be avoided")
    );
    assert_eq!(
        find_entry(entries, "M-UNSAFE")["why"].as_str(),
        Some("memory safety and a minimal attack surface.")
    );
}

#[test]
fn repr_c_at_any_list_position_routes_to_ffi_topic() {
    let dir = TestDir::new("repr-c");
    let file = dir.write("repr.rs", "#[repr(u8, C)]\npub enum Tag { A, B }\n");
    let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_eq!(slugs(topics(&doc)), ["ffi-guidelines"]);
}

#[test]
fn repr_inside_identifier_or_nested_list_does_not_route_to_ffi_topic() {
    let dir = TestDir::new("repr-not-c");
    let cases = [
        ("identifier.rs", "// my_repr(u8, C)\nfn call() {}\n"),
        ("nested.rs", "#[repr(foo(a, C, b))]\nstruct Wrapped;\n"),
    ];
    for (name, contents) in cases {
        let file = dir.write(name, contents);
        let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
        assert_baseline(&doc);
        assert_empty(selected(&doc));
        assert_empty(topics(&doc));
    }
}

/// The file from issue #17: every signal word sits in a comment, doc comment or string.
const SIGNAL_WORDS_OUTSIDE_CODE: &str = r#"//! This crate never calls `panic!` and has no `unsafe {}` blocks.
// We removed the old `extern "C"` bindings and every `macro_rules!` helper.
fn main() {
    println!("async fn and static mut are not used here");
}
"#;

#[test]
fn signal_words_in_comments_and_strings_select_only_the_baseline() {
    let dir = TestDir::new("signal-words-outside-code");
    let file = dir.write("main.rs", SIGNAL_WORDS_OUTSIDE_CODE);
    let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));
}

#[test]
fn each_comment_and_literal_form_hides_signals_but_not_the_code_after_it() {
    let dir = TestDir::new("comment-literal-forms");
    let cases = [
        (
            "line_comment.rs",
            "// extern \"C\" macro_rules! async fn panic!() static mut #[test]\n",
        ),
        (
            "nested_block_comment.rs",
            "/* outer /* inner */ extern \"C\" macro_rules! async fn panic!() static mut */\n",
        ),
        (
            "outer_doc_comment.rs",
            "/// extern \"C\" macro_rules! async fn panic!() static mut #[test]\n",
        ),
        (
            "inner_doc_comment.rs",
            "//! extern \"C\" macro_rules! async fn panic!() static mut #[test]\n",
        ),
        (
            "block_doc_comments.rs",
            "/** extern \"C\" macro_rules! */\n/*! async fn panic!() static mut #[test] */\n",
        ),
        (
            "string.rs",
            r#"const S: &str = "say \"extern \"C\" macro_rules! async fn panic!() static mut\" \\";"#,
        ),
        (
            "byte_string.rs",
            r#"const B: &[u8] = b"extern \"C\" macro_rules! async fn panic!() static mut";"#,
        ),
        (
            "raw_string.rs",
            r#"const R: &str = r"macro_rules! async fn panic!() static mut #[test] \";"#,
        ),
        (
            "raw_string_with_hashes.rs",
            r###"const R: &str = r##"a "# b extern "C" macro_rules! async fn panic!() static mut"##;"###,
        ),
        (
            "raw_byte_string.rs",
            r##"const R: &[u8] = br#"extern "C" macro_rules! async fn panic!() static mut"#;"##,
        ),
        (
            "c_string.rs",
            r#"const C: &CStr = c"macro_rules! async fn panic!() static mut #[test]";"#,
        ),
        (
            "char_literals.rs",
            r#"const Q: char = '"'; const E: char = '\''; const B: u8 = b'"'; const S: &str = "extern \"C\" macro_rules! panic!()";"#,
        ),
        (
            "lifetimes.rs",
            "fn first<'a>(items: &'a [u8]) -> &'a u8 { &items[0] } // don't use extern \"C\" or macro_rules! here\n",
        ),
    ];
    for (name, hidden) in cases {
        let file = dir.write(
            name,
            &format!("{hidden}\nfn main() {{\n    unsafe {{}}\n}}\n"),
        );
        let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
        assert_baseline(&doc);
        assert_eq!(
            ids(selected(&doc)),
            ["M-UNSAFE-IMPLIES-UB", "M-UNSAFE", "M-UNSOUND"],
            "case {name}"
        );
        assert_empty(topics(&doc));
    }
}

#[test]
fn extern_abi_string_still_routes_to_ffi_topic() {
    let dir = TestDir::new("extern-abi");
    let cases = [
        ("c.rs", "pub extern \"C\" fn call() {}\n"),
        ("c_unwind.rs", "pub extern \"C-unwind\" fn call() {}\n"),
        (
            "after_comment.rs",
            "// \"C\" in a comment\npub extern \"C\" fn call() -> &'static str { \"text\" }\n",
        ),
    ];
    for (name, contents) in cases {
        let file = dir.write(name, contents);
        let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
        assert_baseline(&doc);
        assert_empty(selected(&doc));
        assert_eq!(slugs(topics(&doc)), ["ffi-guidelines"], "case {name}");
    }
}

#[test]
fn extern_abi_string_after_a_comment_or_line_break_routes_to_ffi_topic() {
    let dir = TestDir::new("extern-abi-gap");
    let cases = [
        ("comment.rs", "extern /* abi */ \"C\" fn f() {}\n"),
        ("line_break.rs", "extern\n\"C\" fn f() {}\n"),
    ];
    for (name, contents) in cases {
        let file = dir.write(name, contents);
        let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
        assert_baseline(&doc);
        assert_empty(selected(&doc));
        assert_eq!(slugs(topics(&doc)), ["ffi-guidelines"], "case {name}");
    }
}

#[test]
fn static_lifetime_on_a_mut_reference_does_not_select_avoid_statics() {
    let dir = TestDir::new("static-lifetime-ref");
    let file = dir.write("reference.rs", "fn f(x: &'static mut u8) -> u8 { *x }\n");
    let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));

    let file = dir.write("declaration.rs", "pub static mut X: u8 = 0;\n");
    let doc = json_doc(&run(&["route", "--file", path_arg(&file), "--json"]));
    assert_eq!(ids(selected(&doc)), ["M-AVOID-STATICS"]);
}

#[test]
fn text_output_orders_sections_omits_empty_headings_and_prints_hint() {
    let file = fixture("unsafe.rs");
    let output = run(&["route", "--file", path_arg(&file)]);
    assert_eq!(output.exit_code, 0);
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(!text.contains('\u{1b}'));
    let selected_pos = text
        .find("## Selected guidelines")
        .expect("has Selected guidelines heading");
    assert!(!text.contains("## Selected topics"));
    let baseline_pos = text.find("## Baseline").expect("has Baseline heading");
    assert!(selected_pos < baseline_pos);
    assert!(
        text.contains("- `M-UNSAFE` Unsafe needs reason, should be avoided: memory safety and a minimal attack surface.\n  - `unsafe`")
    );
    assert!(text.contains("- `M-DOCUMENTED-MAGIC` Magic values are documented"));
    assert!(
        text.ends_with(&format!("\n\n{DRILL_DOWN_HINT}\n")),
        "unexpected ending:\n{text}"
    );

    let lib_repo = fixture("lib-crate");
    let lib_output = run(&["route", "--repo", path_arg(&lib_repo)]);
    assert_eq!(lib_output.exit_code, 0);
    assert_eq!(stderr(&lib_output), "");
    let lib_text = stdout(&lib_output);
    assert!(!lib_text.contains("## Selected guidelines"));
    let lib_topics_pos = lib_text
        .find("## Selected topics")
        .expect("has Selected topics heading");
    let lib_baseline_pos = lib_text.find("## Baseline").expect("has Baseline heading");
    assert!(lib_topics_pos < lib_baseline_pos);
    assert!(lib_text.contains(
        "- `libraries-building-guidelines`: Libraries / Building Guidelines (3 guidelines)\n  - package has a library target, so library guidelines apply"
    ));
    assert!(
        lib_text.ends_with(&format!("\n\n{DRILL_DOWN_HINT}\n")),
        "unexpected ending:\n{lib_text}"
    );

    let bin_repo = fixture("bin-crate");
    let combined = run(&[
        "route",
        "--task",
        "write a proc macro",
        "--repo",
        path_arg(&bin_repo),
    ]);
    assert_eq!(combined.exit_code, 0);
    assert_eq!(stderr(&combined), "");
    let combined_text = stdout(&combined);
    let g_pos = combined_text
        .find("## Selected guidelines")
        .expect("has Selected guidelines heading");
    let t_pos = combined_text
        .find("## Selected topics")
        .expect("has Selected topics heading");
    let b_pos = combined_text
        .find("## Baseline")
        .expect("has Baseline heading");
    assert!(g_pos < t_pos && t_pos < b_pos);
    assert!(
        combined_text.ends_with(&format!("\n\n{DRILL_DOWN_HINT}\n")),
        "unexpected ending:\n{combined_text}"
    );
}

#[test]
fn library_crate_routes_to_library_topics_and_expands_with_flag() {
    let repo = fixture("lib-crate");
    let manifest = repo.join("Cargo.toml");
    for args in [
        &["route", "--repo", path_arg(&repo), "--json"][..],
        &["route", "--file", path_arg(&manifest), "--json"][..],
    ] {
        let doc = json_doc(&run(args));
        assert_baseline(&doc);
        let entries = selected(&doc);
        assert!(
            entries.len() <= 10,
            "expected at most 10 selected guidelines, got {}",
            entries.len()
        );
        assert_empty(entries);

        let topic_entries = topics(&doc);
        assert_eq!(slugs(topic_entries), LIBRARY_TOPIC_SLUGS);
        for topic in topic_entries {
            assert_json_keys(topic, &["count", "reasons", "slug", "title"]);
            assert_eq!(
                reasons(topic),
                ["package has a library target, so library guidelines apply"]
            );
        }
        assert_eq!(
            find_topic(topic_entries, "libraries-building-guidelines")["title"].as_str(),
            Some("Libraries / Building Guidelines")
        );
        assert_eq!(
            find_topic(topic_entries, "libraries-building-guidelines")["count"].as_u64(),
            Some(3)
        );
        assert_eq!(
            find_topic(topic_entries, "libraries-interoperability-guidelines")["count"].as_u64(),
            Some(7)
        );
        assert_eq!(
            find_topic(topic_entries, "libraries-resilience-guidelines")["count"].as_u64(),
            Some(9)
        );
        assert_eq!(
            find_topic(topic_entries, "libraries-ux-guidelines")["count"].as_u64(),
            Some(14)
        );
    }

    for args in [
        &["route", "--repo", path_arg(&repo), "--expand", "--json"][..],
        &["route", "--file", path_arg(&manifest), "--expand", "--json"][..],
    ] {
        let doc = json_doc(&run(args));
        assert_baseline(&doc);
        assert_empty(topics(&doc));
        let entries = selected(&doc);
        let entry_ids = ids(entries);
        assert!(entry_ids.contains(&"M-OOBE"));
        assert!(entry_ids.contains(&"M-DONT-LEAK-TYPES"));
        assert!(entry_ids.contains(&"M-AVOID-STATICS"));
        assert!(entry_ids.contains(&"M-ERRORS-CANONICAL-STRUCTS"));
        assert!(!entry_ids.contains(&"M-APP-ERROR"));
        assert_eq!(
            find_entry(entries, "M-OOBE")["section"].as_str(),
            Some("libraries-building-guidelines")
        );
    }
}

#[test]
fn binary_only_crate_routes_to_application_topic_and_expands_to_app_error() {
    let repo = fixture("bin-crate");
    let manifest = repo.join("Cargo.toml");
    for args in [
        &["route", "--repo", path_arg(&repo), "--json"][..],
        &["route", "--file", path_arg(&manifest), "--json"][..],
    ] {
        let doc = json_doc(&run(args));
        assert_baseline(&doc);
        assert_empty(selected(&doc));

        let topic_entries = topics(&doc);
        assert_eq!(slugs(topic_entries), ["application-guidelines"]);
        let app_topic = find_topic(topic_entries, "application-guidelines");
        assert_json_keys(app_topic, &["count", "reasons", "slug", "title"]);
        assert_eq!(app_topic["title"].as_str(), Some("Application Guidelines"));
        assert_eq!(app_topic["count"].as_u64(), Some(3));
        assert_eq!(
            reasons(app_topic),
            ["package has only a binary target, so application guidelines apply"]
        );
    }

    let list_doc: Value = serde_json::from_str(&stdout(&run(&[
        "list",
        "--topic",
        "application-guidelines",
        "--json",
    ])))
    .expect("list JSON is valid");
    let list_ids = ids(list_doc.as_array().expect("list JSON is an array"));
    assert_eq!(list_ids, ["M-APP-ERROR", "M-MIMALLOC-APPS", "M-TARGET-CPU"]);

    for args in [
        &["route", "--repo", path_arg(&repo), "--expand", "--json"][..],
        &["route", "--file", path_arg(&manifest), "--expand", "--json"][..],
    ] {
        let doc = json_doc(&run(args));
        assert_baseline(&doc);
        assert_empty(topics(&doc));
        let entries = selected(&doc);
        assert_eq!(
            ids(entries),
            ["M-APP-ERROR", "M-MIMALLOC-APPS", "M-TARGET-CPU"]
        );
        assert_eq!(
            find_entry(entries, "M-APP-ERROR")["section"].as_str(),
            Some("application-guidelines")
        );
    }
}

#[test]
fn manifest_tables_and_mixed_crate_follow_library_precedence() {
    let dir = TestDir::new("targets");
    let lib_table = dir.write(
        "lib-table/Cargo.toml",
        "[package]\nname = \"only-lib\"\n\n[lib]\npath = \"custom.rs\"\n",
    );
    let lib_doc = json_doc(&run(&["route", "--file", path_arg(&lib_table), "--json"]));
    assert_eq!(slugs(topics(&lib_doc)), LIBRARY_TOPIC_SLUGS);

    let bin_table = dir.write(
        "bin-table/Cargo.toml",
        "[package]\nname = \"only-bin\"\n\n[[bin]]\nname = \"only-bin\"\npath = \"custom.rs\"\n",
    );
    let bin_doc = json_doc(&run(&["route", "--file", path_arg(&bin_table), "--json"]));
    assert_eq!(slugs(topics(&bin_doc)), ["application-guidelines"]);

    let mixed_dir = dir.path.join("mixed");
    dir.write("mixed/Cargo.toml", "[package]\nname = \"mixed\"\n");
    dir.write("mixed/src/lib.rs", "pub fn ok() {}\n");
    dir.write("mixed/src/main.rs", "fn main() {}\n");
    let mixed_doc = json_doc(&run(&["route", "--repo", path_arg(&mixed_dir), "--json"]));
    assert_eq!(slugs(topics(&mixed_doc)), LIBRARY_TOPIC_SLUGS);
}

#[test]
fn manifest_workspace_header_inside_a_string_adds_no_project_topic() {
    let dir = TestDir::new("manifest-workspace-in-string");
    let manifest = dir.write(
        "Cargo.toml",
        "[package]\nname = \"in-string\"\ndescription = \"\"\"\n[workspace]\n\"\"\"\n",
    );
    let doc = json_doc(&run(&["route", "--file", path_arg(&manifest), "--json"]));
    assert_baseline(&doc);
    assert_empty(topics(&doc));
    assert_empty(selected(&doc));
}

#[test]
fn manifest_workspace_in_dotted_keys_or_inline_table_adds_project_topic() {
    let dir = TestDir::new("manifest-workspace-keys");
    for (name, text) in [
        ("dotted", "workspace.members = [\"a\"]\n"),
        ("inline", "workspace = { members = [\"a\"] }\n"),
    ] {
        let manifest = dir.write(&format!("{name}/Cargo.toml"), text);
        let doc = json_doc(&run(&["route", "--file", path_arg(&manifest), "--json"]));
        assert_baseline(&doc);
        assert_eq!(slugs(topics(&doc)), ["project-guidelines"], "{name}");
    }
}

#[test]
fn manifest_that_is_not_valid_toml_warns_and_adds_no_signals() {
    let dir = TestDir::new("manifest-not-toml");
    let manifest = dir.write(
        "Cargo.toml",
        "[package]\nname = \"broken-sys\"\n\n[workspace]\n\n[dependencies\n",
    );
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    let output = run(&["route", "--file", path_arg(&manifest), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 warning line, got:\n{warn}");
    assert!(
        lines[0].contains(path_arg(&manifest)),
        "warning does not name the manifest:\n{warn}"
    );
    assert!(
        lines[0].contains("cannot parse"),
        "warning does not say the manifest did not parse:\n{warn}"
    );
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_empty(topics(&doc));
    assert_empty(selected(&doc));
}

#[test]
fn invalid_file_manifest_warning_accumulates_with_other_inputs() {
    let dir = TestDir::new("manifest-not-toml-accumulate");
    let bad_manifest = dir.write(
        "Cargo.toml",
        "[package]\nname = \"broken-sys\"\n\n[features]\n\n[dependencies\n",
    );
    let good_file = dir.write("good.rs", "pub unsafe fn good() {}\n");
    let output = run(&[
        "route",
        "--file",
        path_arg(&bad_manifest),
        "--file",
        path_arg(&good_file),
        "--json",
    ]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 warning line, got:\n{warn}");
    assert!(
        lines[0].contains(path_arg(&bad_manifest)),
        "warning does not name the manifest:\n{warn}"
    );
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "explicit valid file was skipped: {selected_ids:?}"
    );
    assert!(
        !selected_ids.contains(&"M-FEATURES-ADDITIVE"),
        "invalid manifest leaked signals: {selected_ids:?}"
    );
}

#[test]
fn proc_macro_fixture_routes_to_macros_topic_and_expands() {
    let repo = fixture("proc-macro-crate");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    let topic_entries = topics(&doc);
    assert_eq!(
        slugs(topic_entries),
        [
            "macros-guidelines",
            "libraries-building-guidelines",
            "libraries-interoperability-guidelines",
            "libraries-resilience-guidelines",
            "libraries-ux-guidelines",
        ]
    );
    assert!(
        reasons(find_topic(topic_entries, "macros-guidelines"))
            .iter()
            .any(|reason| reason.contains("proc-macro = true"))
    );

    let expanded = json_doc(&run(&[
        "route",
        "--repo",
        path_arg(&repo),
        "--expand",
        "--json",
    ]));
    assert_baseline(&expanded);
    assert_empty(topics(&expanded));
    let entries = selected(&expanded);
    assert!(ids(entries).contains(&"M-PROC-IMPL"));
    assert!(
        reasons(find_entry(entries, "M-PROC-IMPL"))
            .iter()
            .any(|reason| reason.contains("proc-macro = true"))
    );
}

#[test]
fn workspace_fixture_sorts_topics_and_keeps_guideline_entries() {
    let repo = fixture("workspace-repo");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);

    let topic_entries = topics(&doc);
    assert_eq!(
        slugs(topic_entries),
        [
            "libraries-building-guidelines",
            "application-guidelines",
            "ffi-guidelines",
            "macros-guidelines",
            "project-guidelines",
            "libraries-interoperability-guidelines",
            "libraries-resilience-guidelines",
            "libraries-ux-guidelines",
        ]
    );
    assert_eq!(
        reasons(find_topic(topic_entries, "libraries-building-guidelines")).len(),
        3
    );
    let topic_counts: Vec<usize> = topic_entries
        .iter()
        .map(|topic| reasons(topic).len())
        .collect();
    assert_eq!(topic_counts, [3, 1, 1, 1, 1, 1, 1, 1]);

    // Specific guideline rules stay in `selected`, even when their section is
    // also present in `topics` (e.g., `M-AVOID-STATICS` in resilience).
    let entries = selected(&doc);
    let entry_ids = ids(entries);
    assert_eq!(
        entry_ids,
        [
            "M-TAUTOLOGICAL-TESTS",
            "M-INTEGRATION-TESTS",
            "M-TEST-UTIL",
            "M-PANIC-CONTINUATION",
            "M-PANIC-IS-STOP",
            "M-PANIC-MESSAGE",
            "M-PANIC-ON-BUG",
            "M-YIELD-POINTS",
            "M-AVOID-STATICS",
        ]
    );
    assert_eq!(reasons(find_entry(entries, "M-INTEGRATION-TESTS")).len(), 2);
    assert_eq!(reasons(find_entry(entries, "M-AVOID-STATICS")).len(), 1);
    assert!(
        slugs(topic_entries).contains(&"libraries-resilience-guidelines"),
        "expected resilience topic alongside M-AVOID-STATICS"
    );
}

#[test]
fn workspace_fixture_expand_restores_guideline_expansion() {
    let repo = fixture("workspace-repo");
    let expanded = json_doc(&run(&[
        "route",
        "--repo",
        path_arg(&repo),
        "--expand",
        "--json",
    ]));
    assert_baseline(&expanded);
    assert_empty(topics(&expanded));
    let expanded_entries = selected(&expanded);
    let expanded_ids = ids(expanded_entries);

    // Every signal present in the workspace fixture selects its target.
    for expected in [
        "M-CARGO-WORKSPACE",
        "M-FEATURES-ADDITIVE",
        "M-OOBE",
        "M-SYS-CRATES",
        "M-FFI-NAMING",
        "M-EXAMPLE-OVER-PROC",
        "M-YIELD-POINTS",
        "M-PANIC-IS-STOP",
        "M-AVOID-STATICS",
        "M-INTEGRATION-TESTS",
        "M-TEST-UTIL",
        "M-TAUTOLOGICAL-TESTS",
        "M-APP-ERROR",
    ] {
        assert!(
            expanded_ids.contains(&expected),
            "missing {expected} in {expanded_ids:?}"
        );
    }

    assert_eq!(
        reasons(find_entry(expanded_entries, "M-FEATURES-ADDITIVE")).len(),
        3
    );
    assert_eq!(reasons(find_entry(expanded_entries, "M-OOBE")).len(), 3);
    assert_eq!(
        reasons(find_entry(expanded_entries, "M-SYS-CRATES")).len(),
        3
    );
    assert_eq!(
        reasons(find_entry(expanded_entries, "M-INTEGRATION-TESTS")).len(),
        3
    );
    assert_eq!(
        reasons(find_entry(expanded_entries, "M-TEST-UTIL")).len(),
        3
    );
    assert_eq!(
        reasons(find_entry(expanded_entries, "M-AVOID-STATICS")).len(),
        2
    );
    assert_eq!(
        reasons(find_entry(expanded_entries, "M-CARGO-WORKSPACE")).len(),
        1
    );

    let counts: Vec<usize> = expanded_entries
        .iter()
        .map(|entry| reasons(entry).len())
        .collect();
    assert!(
        counts.windows(2).all(|pair| pair[0] >= pair[1]),
        "entries are not sorted by descending reason count: {counts:?}"
    );
    assert_eq!(
        &expanded_ids[..5],
        [
            "M-FEATURES-ADDITIVE",
            "M-OOBE",
            "M-SYS-CRATES",
            "M-INTEGRATION-TESTS",
            "M-TEST-UTIL",
        ]
    );
}

#[test]
fn repo_walk_skips_nested_package_outside_the_root_manifest() {
    let repo = fixture("nested-package");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    assert_eq!(slugs(topics(&doc)), LIBRARY_TOPIC_SLUGS);
    assert_empty(selected(&doc));
}

#[test]
fn repo_walk_keeps_workspace_members_and_drops_excluded_or_unlisted_crates() {
    let repo = fixture("workspace-globs");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let topic_slugs = slugs(topics(&doc));
    for expected in LIBRARY_TOPIC_SLUGS {
        assert!(
            topic_slugs.contains(expected),
            "missing {expected} in {topic_slugs:?}"
        );
    }
    assert!(
        topic_slugs.contains(&"project-guidelines"),
        "workspace manifest lost its project topic: {topic_slugs:?}"
    );
    assert!(
        !topic_slugs.contains(&"application-guidelines"),
        "excluded or unlisted crates leaked: {topic_slugs:?}"
    );
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "included workspace member was skipped: {selected_ids:?}"
    );
    assert!(
        !selected_ids.contains(&"M-PANIC-IS-STOP"),
        "excluded or unlisted crates leaked: {selected_ids:?}"
    );
}

#[test]
fn repo_walk_keeps_path_dependencies_of_the_root_manifest() {
    let repo = fixture("path-dependency");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "inline path dependency was skipped: {selected_ids:?}"
    );
    let topic_slugs = slugs(topics(&doc));
    assert!(
        topic_slugs.contains(&"ffi-guidelines"),
        "table path dependency was skipped: {topic_slugs:?}"
    );
}

#[test]
fn repo_walk_without_root_manifest_scans_every_nested_crate() {
    let repo = fixture("two-crates");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let topic_slugs = slugs(topics(&doc));
    for expected in LIBRARY_TOPIC_SLUGS {
        assert!(
            topic_slugs.contains(expected),
            "missing {expected} in {topic_slugs:?}"
        );
    }
    assert!(
        topic_slugs.contains(&"application-guidelines"),
        "binary crate was skipped: {topic_slugs:?}"
    );
}

#[test]
fn repo_walk_of_this_repository_skips_fixture_crates() {
    let doc = json_doc(&run(&["route", "--repo", ".", "--json"]));
    assert_baseline(&doc);
    let topic_slugs = slugs(topics(&doc));
    assert!(
        !topic_slugs.contains(&"application-guidelines"),
        "fixture binary crates leaked into the scan: {topic_slugs:?}"
    );
    assert!(
        !topic_slugs.contains(&"project-guidelines"),
        "fixture workspace leaked into the scan: {topic_slugs:?}"
    );
}

/// Assert that the panicking binary probe crate left no trace in `doc`.
fn assert_no_binary_probe(doc: &Value) {
    let topic_slugs = slugs(topics(doc));
    assert!(
        !topic_slugs.contains(&"application-guidelines"),
        "a crate outside the root manifest leaked: {topic_slugs:?}"
    );
    let selected_ids = ids(selected(doc));
    assert!(
        !selected_ids.contains(&"M-PANIC-IS-STOP"),
        "a crate outside the root manifest leaked: {selected_ids:?}"
    );
}

#[test]
fn repo_walk_reads_the_root_manifest_of_a_relative_parent_root() {
    let dir = TestDir::new("relative-root");
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"outer\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("src/main.rs", "fn main() {}\n");
    dir.write(
        "a/b/Cargo.toml",
        "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("a/b/src/lib.rs", "pub unsafe fn inner() {}\n");

    let repo = dir.path.join("a/b/../..");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_eq!(slugs(topics(&doc)), ["application-guidelines"]);
    assert_empty(selected(&doc));
}

#[test]
fn repo_walk_ignores_root_manifest_entries_that_leave_the_repository() {
    let dir = TestDir::new("parent-escape");
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [workspace]\nmembers = [\"../../*\"]\n\n\
         [dependencies]\nescape = { path = \"../../sub\" }\n",
    );
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    dir.write(
        "sub/Cargo.toml",
        "[package]\nname = \"sub\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("sub/src/main.rs", "fn main() { panic!(\"escaped\"); }\n");

    let doc = json_doc(&run(&["route", "--repo", path_arg(&dir.path), "--json"]));
    assert_baseline(&doc);
    assert_no_binary_probe(&doc);
}

#[test]
fn repo_walk_counts_a_workspace_metadata_table_as_a_workspace() {
    let repo = fixture("metadata-paths");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    let topic_slugs = slugs(topics(&doc));
    assert!(
        topic_slugs.contains(&"project-guidelines"),
        "missing project-guidelines in {topic_slugs:?}"
    );
}

#[test]
fn repo_walk_ignores_path_keys_outside_dependency_tables() {
    let repo = fixture("metadata-paths");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let topic_slugs = slugs(topics(&doc));
    for expected in LIBRARY_TOPIC_SLUGS {
        assert!(
            topic_slugs.contains(expected),
            "missing {expected} in {topic_slugs:?}"
        );
    }
    assert_no_binary_probe(&doc);
}

#[test]
fn repo_walk_excludes_crates_below_an_excluded_directory() {
    let repo = fixture("workspace-exclude-dir");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "included workspace member was skipped: {selected_ids:?}"
    );
    assert_no_binary_probe(&doc);
}

#[test]
fn repo_walk_reads_dotted_keys_and_skips_multi_line_strings() {
    let repo = fixture("dotted-keys");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let topic_slugs = slugs(topics(&doc));
    assert!(
        topic_slugs.contains(&"ffi-guidelines"),
        "dotted workspace.members was skipped: {topic_slugs:?}"
    );
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "dotted helper.path dependency was skipped: {selected_ids:?}"
    );
    assert_no_binary_probe(&doc);
}

#[test]
fn repo_walk_keeps_included_crates_nested_in_an_unlisted_package() {
    let repo = fixture("nested-under-unlisted");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let topic_slugs = slugs(topics(&doc));
    assert!(
        topic_slugs.contains(&"ffi-guidelines"),
        "workspace member under an unlisted package was skipped: {topic_slugs:?}"
    );
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "path dependency under an unlisted package was skipped: {selected_ids:?}"
    );
    assert!(
        !selected_ids.contains(&"M-INTEGRATION-TESTS"),
        "the unlisted package's tests/ directory leaked: {selected_ids:?}"
    );
    assert_no_binary_probe(&doc);
}

#[cfg(unix)]
#[test]
fn repo_walk_reads_a_symlinked_root_manifest() {
    use std::os::unix::fs::symlink;

    let dir = TestDir::new("symlinked-manifest");
    dir.write(
        "real.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    symlink("real.toml", dir.path.join("Cargo.toml")).expect("creates manifest symlink");
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    dir.write(
        "vendor/Cargo.toml",
        "[package]\nname = \"vendor\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("vendor/src/main.rs", "fn main() { panic!(\"vendor\"); }\n");

    let doc = json_doc(&run(&["route", "--repo", path_arg(&dir.path), "--json"]));
    assert_eq!(slugs(topics(&doc)), LIBRARY_TOPIC_SLUGS);
    assert_no_binary_probe(&doc);
}

#[cfg(unix)]
#[test]
fn repo_walk_warns_when_the_root_manifest_is_a_broken_symlink() {
    use std::os::unix::fs::symlink;

    let dir = TestDir::new("broken-manifest-link");
    let manifest = dir.path.join("Cargo.toml");
    symlink("missing.toml", &manifest).expect("creates manifest symlink");
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    dir.write(
        "vendor/Cargo.toml",
        "[package]\nname = \"vendor\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("vendor/src/main.rs", "fn main() { panic!(\"vendor\"); }\n");

    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 warning line, got:\n{warn}");
    assert!(
        lines[0].contains("cannot read root manifest")
            && lines[0].contains(path_arg(&manifest))
            && lines[0].contains("skipped its signals and nested packages"),
        "warning does not say the root manifest cannot be read and its signals and nested packages were skipped:\n{warn}"
    );
    assert!(
        !lines[0].starts_with("skipped nested packages:"),
        "warning still uses the old misleading prefix:\n{warn}"
    );
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_no_binary_probe(&doc);
}

#[cfg(unix)]
#[test]
fn repo_walk_through_a_symlinked_root_matches_real_path_dependencies() {
    use std::os::unix::fs::symlink;

    let real = TestDir::new("symlinked-root-real");
    let links = TestDir::new("symlinked-root-links");
    let real_name = real
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .expect("test directory name is UTF-8");
    real.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
             [dependencies]\nhelper = {{ path = \"../{real_name}/helper\" }}\n"
        ),
    );
    real.write("src/lib.rs", "pub fn ok() {}\n");
    real.write(
        "helper/Cargo.toml",
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    real.write("helper/src/lib.rs", "pub unsafe fn helper() {}\n");
    let link = links.path.join("repo");
    symlink(&real.path, &link).expect("creates root symlink");

    let doc = json_doc(&run(&["route", "--repo", path_arg(&link), "--json"]));
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "path dependency written through the real root was skipped: {selected_ids:?}"
    );
}

#[test]
fn repo_walk_warns_when_the_root_manifest_is_too_large() {
    let dir = TestDir::new("oversized-manifest");
    let padding = format!("# {}\n", "x".repeat(100)).repeat(11_000);
    let manifest = dir.write(
        "Cargo.toml",
        &format!("[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n{padding}"),
    );
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    dir.write(
        "vendor/Cargo.toml",
        "[package]\nname = \"vendor\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("vendor/src/main.rs", "fn main() { panic!(\"vendor\"); }\n");

    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 warning line, got:\n{warn}");
    assert!(
        lines[0].contains("cannot read root manifest")
            && lines[0].contains(path_arg(&manifest))
            && lines[0].contains("larger than")
            && lines[0].contains("skipped its signals and nested packages"),
        "warning does not name the oversized root manifest and skipped work:\n{warn}"
    );
    assert!(
        !lines[0].starts_with("skipped nested packages:"),
        "warning still uses the old misleading prefix:\n{warn}"
    );
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_no_binary_probe(&doc);
}

#[test]
fn repo_walk_warns_when_the_root_manifest_is_not_valid_toml() {
    let dir = TestDir::new("invalid-manifest");
    let manifest = dir.write(
        "Cargo.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies\n",
    );
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    dir.write(
        "vendor/Cargo.toml",
        "[package]\nname = \"vendor\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("vendor/src/main.rs", "fn main() { panic!(\"vendor\"); }\n");

    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 warning line, got:\n{warn}");
    assert!(
        lines[0].contains("cannot parse root manifest")
            && lines[0].contains(path_arg(&manifest))
            && lines[0].contains("skipped its signals and nested packages"),
        "warning does not name the invalid root manifest and skipped work:\n{warn}"
    );
    assert!(
        !lines[0].starts_with("skipped nested packages:"),
        "warning still uses the old misleading prefix:\n{warn}"
    );
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_no_binary_probe(&doc);
}

#[test]
fn repo_walk_warns_when_a_nested_manifest_is_not_valid_toml_and_continues() {
    let dir = TestDir::new("invalid-nested-manifest");
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [workspace]\nmembers = [\"crates/*\"]\n",
    );
    dir.write("src/lib.rs", "pub fn ok() {}\n");
    let broken_manifest = dir.write(
        "crates/broken/Cargo.toml",
        "[package]\nname = \"broken-sys\"\n\n[lib]\nproc-macro = true\n\n[features]\n\n\
         [dependencies\n",
    );
    dir.write("crates/broken/src/lib.rs", "pub fn ok() {}\n");
    dir.write(
        "crates/good/Cargo.toml",
        "[package]\nname = \"good\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    dir.write("crates/good/src/lib.rs", "pub unsafe fn good() {}\n");

    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected 1 warning line, got:\n{warn}");
    assert!(
        lines[0].contains(path_arg(&broken_manifest)),
        "warning does not name the nested manifest:\n{warn}"
    );
    assert!(
        lines[0].contains("cannot parse"),
        "warning does not say the manifest did not parse:\n{warn}"
    );
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-UNSAFE"),
        "valid crate was skipped: {selected_ids:?}"
    );
    assert!(
        !selected_ids.contains(&"M-SYS-CRATES"),
        "invalid manifest leaked signals: {selected_ids:?}"
    );
    assert!(
        !slugs(topics(&doc)).contains(&"macros-guidelines"),
        "invalid manifest leaked target signals: {:?}",
        slugs(topics(&doc))
    );
}

#[test]
fn file_and_repo_manifest_warnings_accumulate_without_duplicates() {
    let dir = TestDir::new("invalid-manifest-accumulate");
    let file_manifest = dir.write(
        "explicit/Cargo.toml",
        "[package]\nname = \"broken-sys\"\n\n[dependencies\n",
    );
    let repo_manifest = dir.write(
        "repo/Cargo.toml",
        "[package]\nname = \"root\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies\n",
    );
    dir.write("repo/src/lib.rs", "pub fn ok() {}\n");
    let good_file = dir.write("good.rs", "pub unsafe fn good() {}\n");

    let output = run(&[
        "route",
        "--file",
        path_arg(&file_manifest),
        "--file",
        path_arg(&good_file),
        "--repo",
        path_arg(&dir.path.join("repo")),
        "--json",
    ]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 2, "expected 2 warning lines, got:\n{warn}");
    for manifest in [&file_manifest, &repo_manifest] {
        let count = lines
            .iter()
            .filter(|line| line.contains(path_arg(manifest)))
            .count();
        assert_eq!(
            count,
            1,
            "expected one warning for {}, got:\n{warn}",
            manifest.display()
        );
    }
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert!(ids(selected(&doc)).contains(&"M-UNSAFE"));
}

#[test]
fn task_text_routes_through_search_without_stop_word_noise() {
    let doc = json_doc(&run(&["route", "--task", "write a proc macro", "--json"]));
    assert_baseline(&doc);
    assert_empty(topics(&doc));
    let entries = selected(&doc);
    assert_eq!(entries.len(), 5);
    assert!(
        entries
            .iter()
            .all(|entry| entry["section"].as_str() == Some("macros-guidelines"))
    );
    let example_entry = find_entry(entries, "M-EXAMPLE-OVER-PROC");
    assert_eq!(reasons(example_entry), ["task text matches: proc macro"]);
}

#[test]
fn task_reason_managing_errors_in_libraries_stems_and_drops_stop_words() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "managing errors in libraries",
        "--json",
    ]));
    let entries = selected(&doc);
    assert_eq!(
        ids(entries),
        [
            "M-APP-ERROR",
            "M-PANIC-ON-BUG",
            "M-ERRORS-CANONICAL-STRUCTS",
            "M-FROM-ERROR",
        ]
    );
    assert_eq!(
        reasons(find_entry(entries, "M-FROM-ERROR")),
        ["task text matches: errors"]
    );
}

#[test]
fn task_reason_cloning_services_includes_stemmed_cloning() {
    let doc = json_doc(&run(&["route", "--task", "cloning services", "--json"]));
    let entries = selected(&doc);
    assert_eq!(ids(entries), ["M-SERVICES-CLONE"]);
    assert_eq!(
        reasons(find_entry(entries, "M-SERVICES-CLONE")),
        ["task text matches: cloning services"]
    );
}

#[test]
fn task_reason_feature_gates_includes_stemmed_gates() {
    let doc = json_doc(&run(&["route", "--task", "feature gates", "--json"]));
    let entries = selected(&doc);
    assert_eq!(ids(entries), ["M-FEATURES-ADDITIVE", "M-TEST-UTIL"]);
    assert_eq!(
        reasons(find_entry(entries, "M-TEST-UTIL")),
        ["task text matches: feature gates"]
    );
}

#[test]
fn task_reason_m_unsafe_distinguishes_exact_id_from_unsafe_token() {
    let doc = json_doc(&run(&["route", "--task", "M-UNSAFE", "--json"]));
    let entries = selected(&doc);
    assert_eq!(ids(entries), ["M-UNSAFE-IMPLIES-UB", "M-UNSAFE"]);
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE")),
        ["task text matches: m-unsafe"]
    );
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE-IMPLIES-UB")),
        ["task text matches: unsafe"]
    );
}

#[test]
fn task_noise_add_cli_flag_selects_no_guidelines_and_prints_note() {
    let text_out = run(&["route", "--task", "add a CLI flag"]);
    assert_eq!(text_out.exit_code, 0);
    let warn = stderr(&text_out);
    assert_eq!(warn, "msrust route: no guidelines match the task\n");
    let text = stdout(&text_out);
    assert!(!text.contains("## Selected guidelines"));
    assert!(!text.contains("## Selected topics"));
    assert!(text.contains("## Baseline"));
    assert!(!text.contains("M-MIMALLOC-APPS"));
    assert!(!text.contains("M-TEST-UTIL"));

    let json_out = run(&["route", "--task", "add a CLI flag", "--json"]);
    assert_eq!(json_out.exit_code, 0);
    assert_eq!(
        stderr(&json_out),
        "msrust route: no guidelines match the task\n"
    );
    let doc: Value = serde_json::from_str(&stdout(&json_out)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));
}

#[test]
fn task_noise_generic_verbs_and_filler_select_no_guidelines() {
    for task in [
        "fix a bug",
        "refactor this function",
        "refactor this code",
        "fix: bug.",
        "   ",
    ] {
        let output = run(&["route", "--task", task]);
        assert_eq!(output.exit_code, 0, "task: {task:?}");
        assert_eq!(
            stderr(&output),
            "msrust route: no guidelines match the task\n",
            "task: {task:?}"
        );
        let text = stdout(&output);
        assert!(!text.contains("## Selected guidelines"), "task: {task:?}");
        assert!(!text.contains("## Selected topics"), "task: {task:?}");
        assert!(text.contains("## Baseline"), "task: {task:?}");
    }
}

#[test]
fn task_noise_joined_and_inflected_stop_words_select_no_guidelines() {
    for task in [
        "add/fix the code",
        "quick bug-fix",
        "code clean-up",
        "cleaning up the parser",
        "get the parser working",
    ] {
        let output = run(&["route", "--task", task, "--json"]);
        assert_eq!(output.exit_code, 0, "task: {task:?}");
        assert_eq!(
            stderr(&output),
            "msrust route: no guidelines match the task\n",
            "task: {task:?}"
        );
        let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
        assert_baseline(&doc);
        assert_empty(selected(&doc));
        assert_empty(topics(&doc));
    }
}

#[test]
fn task_no_match_with_repo_or_file_keeps_signals_and_omits_note() {
    let bin_repo = fixture("bin-crate");
    let repo_doc = json_doc(&run(&[
        "route",
        "--task",
        "fix a bug",
        "--repo",
        path_arg(&bin_repo),
        "--json",
    ]));
    assert_baseline(&repo_doc);
    assert_empty(selected(&repo_doc));
    assert_eq!(slugs(topics(&repo_doc)), ["application-guidelines"]);

    let unsafe_file = fixture("unsafe.rs");
    let file_doc = json_doc(&run(&[
        "route",
        "--task",
        "refactor this function",
        "--file",
        path_arg(&unsafe_file),
        "--json",
    ]));
    assert_baseline(&file_doc);
    assert_empty(topics(&file_doc));
    assert_eq!(
        ids(selected(&file_doc)),
        ["M-UNSAFE-IMPLIES-UB", "M-UNSAFE", "M-UNSOUND"]
    );
}

#[test]
fn task_add_logging_to_http_client_selects_logging_without_stop_words() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "add logging to the http client",
        "--json",
    ]));
    assert_baseline(&doc);
    assert_empty(topics(&doc));
    let entries = selected(&doc);
    assert_eq!(
        ids(entries),
        ["M-LOG-OVERHEAD", "M-LOG-STRUCTURED", "M-LOG-NOT-PRINT"]
    );
    assert_eq!(
        reasons(find_entry(entries, "M-LOG-STRUCTURED")),
        ["task text matches: logging http"]
    );
    assert_eq!(
        reasons(find_entry(entries, "M-LOG-OVERHEAD")),
        ["task text matches: logging"]
    );
    assert_eq!(
        reasons(find_entry(entries, "M-LOG-NOT-PRINT")),
        ["task text matches: logging"]
    );
}

#[test]
fn task_exact_id_with_stop_word_and_punctuation_still_matches() {
    let doc = json_doc(&run(&["route", "--task", "fix M-UNSAFE,", "--json"]));
    let entries = selected(&doc);
    assert_eq!(ids(entries), ["M-UNSAFE-IMPLIES-UB", "M-UNSAFE"]);
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE")),
        ["task text matches: m-unsafe"]
    );
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE-IMPLIES-UB")),
        ["task text matches: unsafe"]
    );
}

#[test]
fn task_named_id_is_kept_below_the_relevance_floor() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "write integration tests per M-OOBE",
        "--json",
    ]));
    let entries = selected(&doc);
    assert!(
        ids(entries).contains(&"M-OOBE"),
        "selected: {:?}",
        ids(entries)
    );
    assert_eq!(
        reasons(find_entry(entries, "M-OOBE")),
        ["task text matches: m-oobe"]
    );
}

#[test]
fn task_hyphenated_id_is_kept_without_echo_hits() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "static-verification for unsafe code",
        "--json",
    ]));
    let entries = selected(&doc);
    let selected_ids = ids(entries);
    assert!(
        selected_ids.contains(&"M-STATIC-VERIFICATION"),
        "selected: {selected_ids:?}"
    );
    assert!(
        !selected_ids.contains(&"M-AVOID-STATICS"),
        "selected: {selected_ids:?}"
    );
}

#[test]
fn task_naming_an_id_also_selects_hits_for_its_other_words() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "static-verification for unsafe code",
        "--json",
    ]));
    let entries = selected(&doc);
    let selected_ids = ids(entries);
    for expected in ["M-STATIC-VERIFICATION", "M-UNSAFE"] {
        assert!(
            selected_ids.contains(&expected),
            "selected: {selected_ids:?}"
        );
    }
    assert!(
        !selected_ids.contains(&"M-AVOID-STATICS"),
        "selected: {selected_ids:?}"
    );
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE")),
        ["task text matches: unsafe"]
    );
}

#[test]
fn task_unicode_letter_prefix_is_not_an_exact_id() {
    let doc = json_doc(&run(&["route", "--task", "\u{e9}M-UNSAFE", "--json"]));
    let entries = selected(&doc);
    assert!(
        ids(entries).contains(&"M-UNSAFE"),
        "selected: {:?}",
        ids(entries)
    );
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE")),
        ["task text matches: unsafe"]
    );
}

#[test]
fn task_unicode_punctuation_around_a_named_id_still_matches_exactly() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "\u{2014}M-UNSAFE\u{2014}",
        "--json",
    ]));
    let entries = selected(&doc);
    assert_eq!(
        reasons(find_entry(entries, "M-UNSAFE")),
        ["task text matches: m-unsafe"]
    );
}

#[test]
fn task_naming_an_id_does_not_lower_the_floor_for_other_hits() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "set target-cpu for release builds",
        "--json",
    ]));
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&"M-TARGET-CPU"),
        "selected: {selected_ids:?}"
    );
    for weak in ["M-SHRINK-TO-FIT", "M-LATEST-EDITION"] {
        assert!(!selected_ids.contains(&weak), "selected: {selected_ids:?}");
    }
}

#[test]
fn task_naming_ids_selects_exactly_those_ids() {
    let cases: [(&str, &[&str]); 3] = [
        ("target-cpu", &["M-TARGET-CPU"]),
        (
            "follow M-SERVICES-CLONE for the http client service",
            &["M-SERVICES-CLONE"],
        ),
        (
            "fix violations of M-REGULAR-FN and M-ISOLATE-DLL-STATE",
            &["M-REGULAR-FN", "M-ISOLATE-DLL-STATE"],
        ),
    ];
    for (task, expected) in cases {
        let doc = json_doc(&run(&["route", "--task", task, "--json"]));
        let mut selected_ids = ids(selected(&doc));
        selected_ids.sort_unstable();
        let mut expected = expected.to_vec();
        expected.sort_unstable();
        assert_eq!(selected_ids, expected, "task: {task}");
    }
}

#[test]
fn task_words_outside_a_named_id_add_no_second_reason() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "follow M-SERVICES-CLONE for the http client service",
        "--json",
    ]));
    assert_eq!(
        reasons(find_entry(selected(&doc), "M-SERVICES-CLONE")),
        ["task text matches: follow m-services-clone service"]
    );
}

#[test]
fn task_hyphenated_word_that_names_no_guideline_keeps_one_floor() {
    let doc = json_doc(&run(&["route", "--task", "proc-macro errors", "--json"]));
    let mut selected_ids = ids(selected(&doc));
    selected_ids.sort_unstable();
    assert_eq!(
        selected_ids,
        [
            "M-EXAMPLE-OVER-PROC",
            "M-MACRO-MAIN-CRATE",
            "M-MACRO-VERSION-PIN",
            "M-PROC-IMPL",
            "M-PROC-IMPLIED-ITEMS",
        ]
    );
}

fn assert_task_selects(task: &str, expected: &str) {
    let doc = json_doc(&run(&["route", "--task", task, "--json"]));
    let selected_ids = ids(selected(&doc));
    assert!(
        selected_ids.contains(&expected),
        "task: {task:?}, selected: {selected_ids:?}"
    );
}

#[test]
fn task_thread_safe_phrase_selects_types_send() {
    assert_task_selects("make the struct thread safe", "M-TYPES-SEND");
}

#[test]
fn task_thread_safety_phrase_selects_types_send() {
    assert_task_selects("check thread safety", "M-TYPES-SEND");
}

#[test]
fn task_minimum_supported_rust_version_phrase_selects_msrv() {
    assert_task_selects("set the minimum supported rust version", "M-MSRV");
}

#[test]
fn task_threadsafe_phrase_selects_types_send() {
    assert_task_selects("make this threadsafe", "M-TYPES-SEND");
}

#[test]
fn task_minimum_rust_version_phrase_selects_msrv() {
    assert_task_selects("raise the minimum rust version", "M-MSRV");
}

#[test]
fn task_phrase_matches_hyphenated_words_in_any_case() {
    assert_task_selects("make it Thread-Safe", "M-TYPES-SEND");
}

#[test]
fn task_phrase_does_not_match_across_a_full_stop() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "Add a worker thread. Safe shutdown on drop.",
        "--json",
    ]));
    let selected_ids = ids(selected(&doc));
    assert!(
        !selected_ids.contains(&"M-TYPES-SEND"),
        "selected: {selected_ids:?}"
    );
}

#[test]
fn task_new_crate_phrase_selects_latest_edition() {
    assert_task_selects("create a new crate", "M-LATEST-EDITION");
}

#[test]
fn task_new_crate_without_create_does_not_select_latest_edition() {
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "try a new crate for JSON parsing",
        "--json",
    ]));
    let selected_ids = ids(selected(&doc));
    assert!(
        !selected_ids.contains(&"M-LATEST-EDITION"),
        "selected: {selected_ids:?}"
    );
}

#[test]
fn task_spawn_a_task_phrase_selects_yield_points() {
    assert_task_selects("spawn a task on tokio", "M-YIELD-POINTS");
}

#[test]
fn task_method_or_a_function_phrase_selects_regular_fn() {
    assert_task_selects("should this be a method or a function", "M-REGULAR-FN");
}

#[test]
fn task_phrase_does_not_match_across_a_spaced_dash_or_blank_line() {
    for task in [
        "spawn a worker thread\n- safe shutdown on drop",
        "spawn a worker thread\n\nSafe shutdown on drop",
        "worker thread - safe shutdown on drop",
        "worker thread \u{2013} safe shutdown on drop",
    ] {
        let doc = json_doc(&run(&["route", "--task", task, "--json"]));
        let selected_ids = ids(selected(&doc));
        assert!(
            !selected_ids.contains(&"M-TYPES-SEND"),
            "task: {task:?}, selected: {selected_ids:?}"
        );
    }
}

#[test]
fn task_phrase_terms_join_the_words_outside_a_named_id() {
    // M-LINT-OVERRIDE-EXPECT scores 177.0, so the first floor of 70.8 drops
    // M-TYPES-SEND at 59.35. Only the search of the other words selects it.
    let doc = json_doc(&run(&[
        "route",
        "--task",
        "follow M-LINT-OVERRIDE-EXPECT and keep it thread safe",
        "--json",
    ]));
    let selected_ids = ids(selected(&doc));
    for expected in ["M-LINT-OVERRIDE-EXPECT", "M-TYPES-SEND"] {
        assert!(
            selected_ids.contains(&expected),
            "selected: {selected_ids:?}"
        );
    }
}

#[test]
fn task_matching_baseline_or_topic_guideline_keeps_entry_in_selected() {
    let doc = json_doc(&run(&["route", "--task", "magic values", "--json"]));
    assert_baseline(&doc);
    assert_empty(topics(&doc));
    assert!(ids(selected(&doc)).contains(&"M-DOCUMENTED-MAGIC"));
    assert!(ids(baseline(&doc)).contains(&"M-DOCUMENTED-MAGIC"));

    let bin_repo = fixture("bin-crate");
    let overlap = json_doc(&run(&[
        "route",
        "--task",
        "app error",
        "--repo",
        path_arg(&bin_repo),
        "--json",
    ]));
    assert_baseline(&overlap);
    assert!(ids(selected(&overlap)).contains(&"M-APP-ERROR"));
    assert_eq!(slugs(topics(&overlap)), ["application-guidelines"]);
}

#[test]
fn multiple_file_flags_combine_signals() {
    let dir = TestDir::new("multi-file");
    let first = dir.write("first.rs", "pub async fn work() {}\n");
    let second = dir.write("second.rs", "pub fn boom() { panic!(\"stop\"); }\n");
    let tests_file = dir.write("tests/only_tests.rs", "pub fn helper() {}\n");
    let doc = json_doc(&run(&[
        "route",
        "--file",
        path_arg(&first),
        "--file",
        path_arg(&second),
        "--file",
        path_arg(&tests_file),
        "--json",
    ]));
    assert_baseline(&doc);
    assert_empty(topics(&doc));
    let entry_ids = ids(selected(&doc));
    assert!(entry_ids.contains(&"M-YIELD-POINTS"));
    assert!(entry_ids.contains(&"M-PANIC-IS-STOP"));
    assert!(entry_ids.contains(&"M-INTEGRATION-TESTS"));
    assert!(
        reasons(find_entry(selected(&doc), "M-INTEGRATION-TESTS"))
            .iter()
            .any(|reason| reason.contains("tests/"))
    );
}

#[test]
fn explicit_non_rust_file_is_ignored_without_warning() {
    let dir = TestDir::new("explicit-non-rust");
    let notes = dir.write("notes.md", "unsafe { panic!(); }\nmacro_rules! x {}\n");
    dir.write("src/lib.rs", "pub fn ok() {}\n");

    let output = run(&["route", "--file", path_arg(&notes), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    assert_eq!(stderr(&output), "");
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));

    let with_repo = run(&[
        "route",
        "--file",
        path_arg(&notes),
        "--repo",
        path_arg(&dir.path),
        "--json",
    ]);
    assert_eq!(with_repo.exit_code, 0, "stderr: {}", stderr(&with_repo));
    assert_eq!(stderr(&with_repo), "");
    let doc: Value = serde_json::from_str(&stdout(&with_repo)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));

    let source = dir.write("plain.rs", "pub unsafe fn ok() {}\n");
    let doc = json_doc(&run(&["route", "--file", path_arg(&source), "--json"]));
    assert_baseline(&doc);
    assert!(ids(selected(&doc)).contains(&"M-UNSAFE"));
}

#[test]
fn explicit_root_manifest_with_repo_warns_once_and_matches_repo_scan() {
    let dir = TestDir::new("explicit-root-manifest");
    let manifest = dir.write(
        "Cargo.toml",
        "[package]\nname = \"root-sys\"\n\n[lib]\nproc-macro = true\n\n\
         [features]\n\n[workspace]\nmembers = []\n",
    );
    dir.write("src/lib.rs", "pub unsafe fn ok() {}\n");

    let combined = run(&[
        "route",
        "--file",
        path_arg(&manifest),
        "--repo",
        path_arg(&dir.path),
        "--json",
    ]);
    let repo_only = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(combined.exit_code, 0, "stderr: {}", stderr(&combined));
    assert_eq!(stderr(&combined), "");
    let combined_doc: Value =
        serde_json::from_str(&stdout(&combined)).expect("combined stdout is valid JSON");
    let repo_doc: Value =
        serde_json::from_str(&stdout(&repo_only)).expect("repo stdout is valid JSON");
    assert_eq!(combined_doc, repo_doc);

    let invalid = TestDir::new("explicit-root-manifest-invalid");
    let invalid_manifest = invalid.write(
        "Cargo.toml",
        "[package]\nname = \"broken-sys\"\n\n[dependencies\n",
    );
    let output = run(&[
        "route",
        "--file",
        path_arg(&invalid_manifest),
        "--repo",
        path_arg(&invalid.path),
        "--json",
    ]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected one warning, got:\n{warn}");
    assert!(lines[0].contains(path_arg(&invalid_manifest)), "{warn}");
    assert!(lines[0].contains("cannot parse"), "{warn}");
    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));
}

#[test]
fn readme_route_examples_succeed() {
    let task_repo = run(&["route", "--task", "write a proc macro", "--repo", "."]);
    assert_eq!(task_repo.exit_code, 0, "stderr: {}", stderr(&task_repo));
    assert!(stdout(&task_repo).contains("## Selected guidelines"));
    assert!(stdout(&task_repo).contains("## Selected topics"));
    assert!(stdout(&task_repo).contains("## Baseline"));

    let file = run(&["route", "--file", "src/lib.rs"]);
    assert_eq!(file.exit_code, 0, "stderr: {}", stderr(&file));
    assert!(stdout(&file).contains("## Baseline"));

    let expanded = run(&["route", "--repo", ".", "--expand"]);
    assert_eq!(expanded.exit_code, 0, "stderr: {}", stderr(&expanded));
    assert!(stdout(&expanded).contains("## Selected guidelines"));
    assert!(!stdout(&expanded).contains("## Selected topics"));
    assert!(stdout(&expanded).contains("## Baseline"));
}

#[test]
fn missing_or_invalid_paths_exit_one_and_name_the_path() {
    let dir = TestDir::new("missing");
    let missing_file = dir.path.join("no-such-file.rs");
    let missing_repo = dir.path.join("no-such-repo");
    let plain_file = dir.write("plain.rs", "pub fn ok() {}\n");

    let file_out = run(&["route", "--file", path_arg(&missing_file)]);
    assert_eq!(file_out.exit_code, 1);
    assert_eq!(stdout(&file_out), "");
    assert!(stderr(&file_out).contains(path_arg(&missing_file)));

    let repo_out = run(&["route", "--repo", path_arg(&missing_repo)]);
    assert_eq!(repo_out.exit_code, 1);
    assert_eq!(stdout(&repo_out), "");
    assert!(stderr(&repo_out).contains(path_arg(&missing_repo)));

    let not_dir = run(&["route", "--repo", path_arg(&plain_file)]);
    assert_eq!(not_dir.exit_code, 1);
    assert_eq!(stdout(&not_dir), "");
    assert!(stderr(&not_dir).contains("not a directory"));
    assert!(stderr(&not_dir).contains(path_arg(&plain_file)));

    let non_utf8 = dir.path.join("invalid.rs");
    fs::write(&non_utf8, [0xff, 0xfe, b'\n']).expect("writes non-UTF-8 file");
    let non_utf8_out = run(&["route", "--file", path_arg(&non_utf8)]);
    assert_eq!(non_utf8_out.exit_code, 1);
    assert_eq!(stdout(&non_utf8_out), "");
    assert!(stderr(&non_utf8_out).contains(path_arg(&non_utf8)));
}

#[cfg(unix)]
struct RestoreMode {
    path: PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl RestoreMode {
    fn lock(path: &Path, locked: u32, restore: u32) -> Self {
        use std::os::unix::fs::PermissionsExt as _;

        fs::set_permissions(path, fs::Permissions::from_mode(locked)).expect("updates mode");
        Self {
            path: path.to_path_buf(),
            mode: restore,
        }
    }
}

#[cfg(unix)]
impl Drop for RestoreMode {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt as _;

        let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(self.mode));
    }
}

#[cfg(unix)]
#[test]
fn unreadable_explicit_file_and_repo_root_exit_one_and_name_the_path() {
    let dir = TestDir::new("unreadable-explicit");
    let unreadable_file = dir.write("secret.rs", "unsafe { }\n");
    let _file_guard = RestoreMode::lock(&unreadable_file, 0o000, 0o600);

    let file_out = run(&["route", "--file", path_arg(&unreadable_file)]);
    assert_eq!(file_out.exit_code, 1);
    assert_eq!(stdout(&file_out), "");
    assert!(
        stderr(&file_out).contains(path_arg(&unreadable_file)),
        "stderr: {}",
        stderr(&file_out)
    );

    let unreadable_repo = dir.path.join("unreadable-repo");
    fs::create_dir_all(&unreadable_repo).expect("creates repo dir");
    let _repo_guard = RestoreMode::lock(&unreadable_repo, 0o000, 0o700);

    let repo_out = run(&["route", "--repo", path_arg(&unreadable_repo)]);
    assert_eq!(repo_out.exit_code, 1);
    assert_eq!(stdout(&repo_out), "");
    assert!(
        stderr(&repo_out).contains(path_arg(&unreadable_repo)),
        "stderr: {}",
        stderr(&repo_out)
    );
}

#[test]
fn repo_walk_skips_non_utf8_file_with_warning_and_continues() {
    let dir = TestDir::new("non-utf8-repo");
    dir.write("src/ok.rs", "unsafe { }\n");
    let bad = dir.path.join("src/bad.rs");
    fs::write(&bad, [0xff, 0xfe, b'\n']).expect("writes non-UTF-8 file");

    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 1, "expected one warning line, got:\n{warn}");
    assert!(lines[0].contains(path_arg(&bad)), "warning: {}", lines[0]);

    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert!(ids(selected(&doc)).contains(&"M-UNSAFE"));
}

#[cfg(unix)]
#[test]
fn repo_walk_skips_unreadable_entries_with_warnings_and_continues() {
    let dir = TestDir::new("unreadable-repo-walk");
    dir.write("src/ok.rs", "unsafe { }\n");
    let bad_rs = dir.write("src/secret.rs", "panic!(\"hidden\");\n");
    let bad_manifest = dir.write("Cargo.toml", "[package]\nname = \"hidden\"\n");
    let bad_dir = dir.path.join("locked");
    fs::create_dir_all(&bad_dir).expect("creates locked subdir");

    let _rs_guard = RestoreMode::lock(&bad_rs, 0o000, 0o600);
    let _manifest_guard = RestoreMode::lock(&bad_manifest, 0o000, 0o600);
    let _dir_guard = RestoreMode::lock(&bad_dir, 0o000, 0o700);

    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(output.exit_code, 0, "stderr: {}", stderr(&output));
    let warn = stderr(&output);
    let lines: Vec<&str> = warn.lines().collect();
    assert_eq!(lines.len(), 3, "expected 3 warning lines, got:\n{warn}");
    for path in [&bad_rs, &bad_manifest, &bad_dir] {
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains(path_arg(path)))
                .count(),
            1,
            "expected one warning for {}, got:\n{warn}",
            path.display()
        );
    }

    let doc: Value = serde_json::from_str(&stdout(&output)).expect("stdout is valid JSON");
    assert_baseline(&doc);
    assert!(ids(selected(&doc)).contains(&"M-UNSAFE"));
    assert!(!ids(selected(&doc)).contains(&"M-PANIC-IS-STOP"));
}

#[test]
fn no_inputs_is_a_clap_usage_error_and_help_has_no_color() {
    let none = run(&["route"]);
    assert_eq!(none.exit_code, 2);
    assert_eq!(stdout(&none), "");
    assert!(stderr(&none).contains("--task"));

    let help = run(&["route", "--help"]);
    assert_eq!(help.exit_code, 0);
    assert_eq!(stderr(&help), "");
    let text = stdout(&help);
    for expected in [
        "Select guidelines for a task, source file, or repository",
        "--task <TEXT>",
        "--file <PATH>",
        "--repo <DIR>",
        "--expand",
        "Example:\n  msrust route --file src/lib.rs",
    ] {
        assert!(text.contains(expected), "help missing {expected}:\n{text}");
    }
    assert!(!text.contains('\u{1b}'));

    let expand_only = run(&["route", "--expand"]);
    assert_eq!(expand_only.exit_code, 2);
    assert_eq!(stdout(&expand_only), "");
    assert!(stderr(&expand_only).contains("--task"));
}

#[test]
fn repo_walk_skips_target_hidden_dirs_and_oversized_files() {
    let dir = TestDir::new("skips");
    dir.write("src/ok.rs", "pub fn ok() {}\n");
    dir.write("target/generated.rs", "unsafe { }\n");
    dir.write(".hidden/secret.rs", "panic!(\"hidden\");\n");
    let oversized = format!(
        "// {}\nmacro_rules! ignored {{ () => {{}}; }}\n",
        "x".repeat(1_000_000)
    );
    dir.write("src/huge.rs", &oversized);

    let doc = json_doc(&run(&["route", "--repo", path_arg(&dir.path), "--json"]));
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));
}

#[cfg(unix)]
#[test]
fn repo_walk_skips_file_and_directory_symlinks() {
    use std::os::unix::fs::symlink;

    let dir = TestDir::new("symlinks");
    let outside = TestDir::new("symlinks-outside");
    let outside_file = outside.write("unsafe.rs", "unsafe { }\n");
    let outside_dir = outside.path.join("nested");
    outside.write("nested/panic.rs", "panic!(\"outside\");\n");

    dir.write("src/ok.rs", "pub fn ok() {}\n");
    symlink(&outside_file, dir.path.join("src/link.rs")).expect("creates file symlink");
    symlink(&outside_dir, dir.path.join("linked_dir")).expect("creates dir symlink");

    let doc = json_doc(&run(&["route", "--repo", path_arg(&dir.path), "--json"]));
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));
}

#[test]
fn repo_walk_caps_rs_files_at_2000_and_warns_on_stderr() {
    let dir = TestDir::new("cap");
    for index in 0..2000 {
        dir.write(&format!("src/f{index:04}.rs"), "pub fn ok() {}\n");
    }
    let oversized = format!("// {}\nunsafe {{ }}\n", "x".repeat(1_000_000));
    dir.write("src/z_huge.rs", &oversized);

    // Oversized file beyond the 2000th readable file does not trigger truncation.
    let no_warn = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(no_warn.exit_code, 0);
    assert_eq!(stderr(&no_warn), "");

    // One more normal .rs file triggers the cap warning on stderr.
    dir.write("src/z_extra.rs", "unsafe { }\n");
    let capped = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(capped.exit_code, 0);
    assert_eq!(
        stderr(&capped),
        "msrust route: stopped scanning .rs files after 2000 files\n"
    );
    let doc: Value = serde_json::from_str(&stdout(&capped)).expect("valid JSON");
    assert_baseline(&doc);
    assert_empty(selected(&doc));
    assert_empty(topics(&doc));
}

#[test]
fn test_only_panics_do_not_select_panic_guidelines() {
    let dir = TestDir::new("test-only-panic");
    dir.write(
        "Cargo.toml",
        "[package]\nname = \"testing\"\nversion = \"0.1.0\"\n",
    );
    let source = dir.write(
        "src/lib.rs",
        "pub fn f() {} #[cfg(test)] mod tests { #[test] fn t() { Some(1).unwrap(); } }",
    );
    dir.write(
        "tests/integration.rs",
        "fn helper() { unsafe { x.unwrap(); } }",
    );
    dir.write("tests/common/mod.rs", "fn helper() { panic!(); }");
    for output in [
        run(&["route", "--file", path_arg(&source), "--json"]),
        run(&["route", "--repo", path_arg(&dir.path), "--json"]),
    ] {
        let doc = json_doc(&output);
        let ids = ids(selected(&doc));
        assert!(ids.contains(&"M-INTEGRATION-TESTS"));
        assert!(!ids.iter().any(|id| id.starts_with("M-PANIC-")), "{ids:?}");
    }
    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert!(ids(selected(&json_doc(&output))).contains(&"M-UNSAFE"));
    dir.write("src/tests/mixed.rs", "fn f() { x.unwrap(); }");
    let output = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert!(ids(selected(&json_doc(&output))).contains(&"M-PANIC-ON-BUG"));
}
