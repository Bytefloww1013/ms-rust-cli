use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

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

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(relative)
}

fn path_arg(path: &Path) -> &str {
    path.to_str().expect("test path is UTF-8")
}

fn json_doc(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "stderr: {}", stderr(output));
    assert_eq!(stderr(output), "");
    serde_json::from_str(&stdout(output)).expect("stdout is one JSON document")
}

fn selected(doc: &Value) -> &[Value] {
    doc["selected"]
        .as_array()
        .expect("selected is a JSON array")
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

fn find_entry<'a>(entries: &'a [Value], id: &str) -> &'a Value {
    entries
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing entry {id} in {entries:?}"))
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
    assert_json_keys(doc, &["baseline", "selected"]);
    let entries = baseline(doc);
    assert_eq!(ids(entries), BASELINE_IDS);
    for entry in entries {
        assert_json_keys(entry, &["id", "section", "title", "why"]);
        assert_eq!(entry["section"].as_str(), Some("universal-guidelines"));
    }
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
fn text_output_lists_selected_then_baseline_and_show_hint() {
    let file = fixture("unsafe.rs");
    let output = run(&["route", "--file", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(!text.contains('\u{1b}'));
    let selected_pos = text.find("## Selected").expect("has Selected heading");
    let baseline_pos = text.find("## Baseline").expect("has Baseline heading");
    assert!(selected_pos < baseline_pos);
    assert!(
        text.contains("- `M-UNSAFE` Unsafe needs reason, should be avoided: memory safety and a minimal attack surface.\n  - `unsafe`")
    );
    assert!(text.contains("- `M-DOCUMENTED-MAGIC` Magic values are documented"));
    assert!(
        text.ends_with("\n\nRun `msrust show <ID>` to read a guideline in full.\n"),
        "unexpected ending:\n{text}"
    );
}

#[test]
fn library_crate_routes_to_all_library_sections_and_not_app_error() {
    let repo = fixture("lib-crate");
    for args in [
        &["route", "--repo", path_arg(&repo), "--json"][..],
        &[
            "route",
            "--file",
            path_arg(&repo.join("Cargo.toml")),
            "--json",
        ][..],
    ] {
        let doc = json_doc(&run(args));
        assert_baseline(&doc);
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
fn binary_only_crate_routes_to_app_error_and_not_library_sections() {
    let repo = fixture("bin-crate");
    for args in [
        &["route", "--repo", path_arg(&repo), "--json"][..],
        &[
            "route",
            "--file",
            path_arg(&repo.join("Cargo.toml")),
            "--json",
        ][..],
    ] {
        let doc = json_doc(&run(args));
        assert_baseline(&doc);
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
    assert!(ids(selected(&lib_doc)).contains(&"M-OOBE"));
    assert!(!ids(selected(&lib_doc)).contains(&"M-APP-ERROR"));

    let bin_table = dir.write(
        "bin-table/Cargo.toml",
        "[package]\nname = \"only-bin\"\n\n[[bin]]\nname = \"only-bin\"\npath = \"custom.rs\"\n",
    );
    let bin_doc = json_doc(&run(&["route", "--file", path_arg(&bin_table), "--json"]));
    assert!(ids(selected(&bin_doc)).contains(&"M-APP-ERROR"));
    assert!(!ids(selected(&bin_doc)).contains(&"M-OOBE"));

    let mixed_dir = dir.path.join("mixed");
    dir.write("mixed/Cargo.toml", "[package]\nname = \"mixed\"\n");
    dir.write("mixed/src/lib.rs", "pub fn ok() {}\n");
    dir.write("mixed/src/main.rs", "fn main() {}\n");
    let mixed_doc = json_doc(&run(&["route", "--repo", path_arg(&mixed_dir), "--json"]));
    assert!(ids(selected(&mixed_doc)).contains(&"M-OOBE"));
    assert!(!ids(selected(&mixed_doc)).contains(&"M-APP-ERROR"));
}

#[test]
fn proc_macro_fixture_routes_to_macros_section() {
    let repo = fixture("proc-macro-crate");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let entries = selected(&doc);
    assert!(ids(entries).contains(&"M-PROC-IMPL"));
    assert!(
        reasons(find_entry(entries, "M-PROC-IMPL"))
            .iter()
            .any(|reason| reason.contains("proc-macro = true"))
    );
}

#[test]
fn workspace_fixture_covers_signals_and_sorts_by_reason_count_then_order() {
    let repo = fixture("workspace-repo");
    let doc = json_doc(&run(&["route", "--repo", path_arg(&repo), "--json"]));
    assert_baseline(&doc);
    let entries = selected(&doc);
    let entry_ids = ids(entries);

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
            entry_ids.contains(&expected),
            "missing {expected} in {entry_ids:?}"
        );
    }

    // `M-FEATURES-ADDITIVE`, `M-OOBE`, and `M-SYS-CRATES` each get 3 reasons
    // (library target, [features], and -sys name), so they rank ahead of
    // 2-reason and 1-reason entries.
    assert_eq!(reasons(find_entry(entries, "M-FEATURES-ADDITIVE")).len(), 3);
    assert_eq!(reasons(find_entry(entries, "M-OOBE")).len(), 3);
    assert_eq!(reasons(find_entry(entries, "M-SYS-CRATES")).len(), 3);
    assert_eq!(reasons(find_entry(entries, "M-INTEGRATION-TESTS")).len(), 3);
    assert_eq!(reasons(find_entry(entries, "M-TEST-UTIL")).len(), 3);
    assert_eq!(reasons(find_entry(entries, "M-AVOID-STATICS")).len(), 2);
    assert_eq!(reasons(find_entry(entries, "M-CARGO-WORKSPACE")).len(), 1);

    let counts: Vec<usize> = entries.iter().map(|entry| reasons(entry).len()).collect();
    assert!(
        counts.windows(2).all(|pair| pair[0] >= pair[1]),
        "entries are not sorted by descending reason count: {counts:?}"
    );
    assert_eq!(
        &entry_ids[..5],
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
fn task_text_routes_through_search_without_stop_word_noise() {
    let doc = json_doc(&run(&["route", "--task", "write a proc macro", "--json"]));
    assert_baseline(&doc);
    let entries = selected(&doc);
    assert_eq!(entries.len(), 5);
    assert!(
        entries
            .iter()
            .any(|entry| entry["section"].as_str() == Some("macros-guidelines"))
    );
    let example_entry = find_entry(entries, "M-EXAMPLE-OVER-PROC");
    assert_eq!(
        reasons(example_entry),
        ["task text matches: write proc macro"]
    );
}

#[test]
fn task_matching_baseline_guideline_keeps_entry_in_both_lists() {
    let doc = json_doc(&run(&["route", "--task", "magic values", "--json"]));
    assert_baseline(&doc);
    assert!(ids(selected(&doc)).contains(&"M-DOCUMENTED-MAGIC"));
    assert!(ids(baseline(&doc)).contains(&"M-DOCUMENTED-MAGIC"));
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
fn readme_route_examples_succeed() {
    let task_repo = run(&["route", "--task", "write a proc macro", "--repo", "."]);
    assert_eq!(
        task_repo.status.code(),
        Some(0),
        "stderr: {}",
        stderr(&task_repo)
    );
    assert!(stdout(&task_repo).contains("## Selected"));
    assert!(stdout(&task_repo).contains("## Baseline"));

    let file = run(&["route", "--file", "src/lib.rs"]);
    assert_eq!(file.status.code(), Some(0), "stderr: {}", stderr(&file));
    assert!(stdout(&file).contains("## Selected"));
    assert!(stdout(&file).contains("## Baseline"));
}

#[test]
fn missing_or_invalid_paths_exit_one_and_name_the_path() {
    let dir = TestDir::new("missing");
    let missing_file = dir.path.join("no-such-file.rs");
    let missing_repo = dir.path.join("no-such-repo");
    let plain_file = dir.write("plain.rs", "pub fn ok() {}\n");

    let file_out = run(&["route", "--file", path_arg(&missing_file)]);
    assert_eq!(file_out.status.code(), Some(1));
    assert_eq!(stdout(&file_out), "");
    assert!(stderr(&file_out).contains(path_arg(&missing_file)));

    let repo_out = run(&["route", "--repo", path_arg(&missing_repo)]);
    assert_eq!(repo_out.status.code(), Some(1));
    assert_eq!(stdout(&repo_out), "");
    assert!(stderr(&repo_out).contains(path_arg(&missing_repo)));

    let not_dir = run(&["route", "--repo", path_arg(&plain_file)]);
    assert_eq!(not_dir.status.code(), Some(1));
    assert_eq!(stdout(&not_dir), "");
    assert!(stderr(&not_dir).contains("not a directory"));
    assert!(stderr(&not_dir).contains(path_arg(&plain_file)));
}

#[test]
fn no_inputs_is_a_clap_usage_error_and_help_has_no_color() {
    let none = run(&["route"]);
    assert_eq!(none.status.code(), Some(2));
    assert_eq!(stdout(&none), "");
    assert!(stderr(&none).contains("--task"));

    let help = run(&["route", "--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert_eq!(stderr(&help), "");
    let text = stdout(&help);
    for expected in [
        "Select guidelines for a task, source file, or repository",
        "--task <TEXT>",
        "--file <PATH>",
        "--repo <DIR>",
        "Example:\n  msrust route --file src/lib.rs",
    ] {
        assert!(text.contains(expected), "help missing {expected}:\n{text}");
    }
    assert!(!text.contains('\u{1b}'));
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
    assert!(selected(&doc).is_empty(), "got: {:?}", selected(&doc));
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
    assert!(selected(&doc).is_empty(), "got: {:?}", selected(&doc));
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
    assert_eq!(no_warn.status.code(), Some(0));
    assert_eq!(stderr(&no_warn), "");

    // One more normal .rs file triggers the cap warning on stderr.
    dir.write("src/z_extra.rs", "unsafe { }\n");
    let capped = run(&["route", "--repo", path_arg(&dir.path), "--json"]);
    assert_eq!(capped.status.code(), Some(0));
    assert!(
        stderr(&capped).contains("2000"),
        "expected cap warning, got: {}",
        stderr(&capped)
    );
    let doc: Value = serde_json::from_str(&stdout(&capped)).expect("valid JSON");
    assert!(selected(&doc).is_empty(), "2001st file should be skipped");
}
