use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use clap::CommandFactory;
use ms_rust_cli::cli::Cli;

/// Subcommands named in the agents block.
const BLOCK_COMMANDS: &[&str] = &[
    "agents", "info", "list", "route", "search", "show", "topics",
];

/// Temporary allowlist for subcommands added by issues 3 (`search`) and 4 (`route`).
const PENDING_BLOCK_COMMANDS: &[&str] = &["route", "search"];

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

fn path_arg(path: &Path) -> &str {
    path.to_str().expect("test path is UTF-8")
}

fn block_commands(block: &str) -> BTreeSet<String> {
    block
        .split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| span.strip_prefix("msrust "))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("msrust-agents-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("creates test directory");
        Self { path }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn agents_prints_the_block_with_every_required_instruction() {
    let output = run(&["agents"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let block = stdout(&output);
    assert!(block.starts_with("## Microsoft Pragmatic Rust Guidelines\n"));
    assert!(block.lines().count() < 40, "block is too long");
    assert!(!block.contains("<!-- msrust:start -->"));
    assert!(!block.contains("<!-- msrust:end -->"));
    assert!(block.contains("Before you write or review Rust"));
    assert!(block.contains("msrust route --task \"<what you are about to do>\" --repo ."));
    assert!(block.contains("msrust route --file src/lib.rs"));
    assert!(block.contains("Read each selected guideline with `msrust show <ID>`"));
    assert!(block.contains("Use `msrust search` for anything else"));
    assert!(block.contains("msrust search <words>"));
    assert!(block.contains("msrust search <words> --full"));
    assert!(block.contains("Cite guideline ids"));
    assert!(block.contains("Prefer `--json` when parsing"));
}

#[test]
fn block_names_only_real_subcommands_except_pending_ones() {
    let output = run(&["agents"]);
    assert_eq!(output.status.code(), Some(0));
    let block = stdout(&output);

    let named = block_commands(&block);
    let expected: BTreeSet<String> = BLOCK_COMMANDS
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    assert_eq!(named, expected);

    let cli = Cli::command();
    let real: BTreeSet<String> = cli
        .get_subcommands()
        .map(|command| command.get_name().to_owned())
        .collect();
    for command in &real {
        assert!(
            named.contains(command),
            "subcommand {command} has no example in the block"
        );
    }
    for command in BLOCK_COMMANDS {
        if PENDING_BLOCK_COMMANDS.contains(command) {
            continue;
        }
        assert!(
            real.contains(*command),
            "block names unknown subcommand {command}"
        );
    }
}

#[test]
fn agents_help_gives_an_example_without_color() {
    let output = run(&["agents", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    assert!(text.contains("Print instructions for agents, or write them to a Markdown file"));
    assert!(text.contains("Example:\n  msrust agents --write AGENTS.md"));
    assert!(!text.contains('\u{1b}'));
}

#[test]
fn agents_write_creates_missing_file_and_is_idempotent() {
    let dir = TestDir::new("missing");
    let file = dir.file("AGENTS.md");
    let path = path_arg(&file);

    let first = run(&["agents", "--write", path]);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(stderr(&first), "");
    assert_eq!(
        stdout(&first),
        format!("Wrote agent instructions to {path}\n")
    );

    let expected_block = stdout(&run(&["agents"]));
    let expected = format!(
        "<!-- msrust:start -->\n{}\n<!-- msrust:end -->\n",
        expected_block.trim_end_matches('\n')
    );
    let after_first = fs::read(&file).expect("reads created file");
    assert_eq!(
        String::from_utf8(after_first.clone()).expect("file is UTF-8"),
        expected
    );
    assert_eq!(fs::read_dir(&dir.path).expect("reads test dir").count(), 1);

    let second = run(&["agents", "--write", path]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(stderr(&second), "");
    assert_eq!(
        stdout(&second),
        format!("Wrote agent instructions to {path}\n")
    );
    assert_eq!(fs::read(&file).expect("reads updated file"), after_first);
}

#[test]
fn agents_write_json_reports_written_path() {
    let dir = TestDir::new("write-json");
    let file = dir.file("AGENTS.md");
    let path = path_arg(&file);

    let output = run(&["agents", "--write", path, "--json"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let document: serde_json::Value =
        serde_json::from_str(&stdout(&output)).expect("stdout is one JSON document");
    let object = document.as_object().expect("JSON output is an object");
    assert_eq!(object.len(), 1);
    assert_eq!(
        object.get("written").and_then(serde_json::Value::as_str),
        Some(path)
    );
    assert!(
        fs::read(&file)
            .expect("reads created file")
            .starts_with(b"<!-- msrust:start -->")
    );
}

#[test]
fn agents_write_appends_block_after_existing_bytes() {
    let dir = TestDir::new("append");
    let file = dir.file("CLAUDE.md");
    let original = b"# Project agents\r\n\r\nKeep this line: caf\xc3\xa9.\r\n".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let after_first = fs::read(&file).expect("reads appended file");
    assert!(after_first.starts_with(&original));
    let remainder = &after_first[original.len()..];
    let text = String::from_utf8(remainder.to_vec()).expect("appended text is UTF-8");
    assert!(text.starts_with("\n<!-- msrust:start -->\n"));
    assert!(text.ends_with("<!-- msrust:end -->\n"));

    let second = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(
        fs::read(&file).expect("reads file after second write"),
        after_first
    );
}

#[test]
fn agents_write_appends_block_without_trailing_newline() {
    let dir = TestDir::new("append-no-newline");
    let file = dir.file("AGENTS.md");
    let original = b"# Agents without final newline".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    let after = fs::read(&file).expect("reads appended file");
    assert!(after.starts_with(&original));
    let remainder = String::from_utf8(after[original.len()..].to_vec()).expect("UTF-8");
    assert!(remainder.starts_with("\n\n<!-- msrust:start -->\n"));
    assert!(remainder.ends_with("<!-- msrust:end -->\n"));
}

#[test]
fn agents_write_replaces_old_block_and_preserves_outside_bytes() {
    let dir = TestDir::new("replace");
    let file = dir.file("AGENTS.md");
    let before = b"# Agents\r\n\r\nBefore marker: \xff\xe2\x9c\x93\r\n".to_vec();
    let after = b"\r\nAfter marker: keep bytes.\r\n".to_vec();
    let mut original = Vec::new();
    original.extend_from_slice(&before);
    original.extend_from_slice(b"<!-- msrust:start -->\r\nold instructions\r\n<!-- msrust:end -->");
    original.extend_from_slice(&after);
    fs::write(&file, &original).expect("writes seed file");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let block = stdout(&run(&["agents"]));
    let section = format!(
        "<!-- msrust:start -->\n{}\n<!-- msrust:end -->",
        block.trim_end_matches('\n')
    )
    .into_bytes();
    let mut expected = Vec::new();
    expected.extend_from_slice(&before);
    expected.extend_from_slice(&section);
    expected.extend_from_slice(&after);
    let after_first = fs::read(&file).expect("reads replaced file");
    assert_eq!(after_first, expected);

    let second = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(
        fs::read(&file).expect("reads file after second write"),
        after_first
    );
}

#[test]
fn agents_write_rejects_unmatched_markers_without_changing_file() {
    let dir = TestDir::new("unmatched");
    let file = dir.file("AGENTS.md");
    let original = b"<!-- msrust:start -->\nold\n".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).contains("start marker has no end marker"));
    assert_eq!(fs::read(&file).expect("reads unchanged file"), original);
}

fn assert_write_rejected(file: &Path, original: &[u8], expected_error: &str) {
    let output = run(&["agents", "--write", path_arg(file)]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert!(error.contains(expected_error), "stderr: {error}");
    assert!(error.contains(path_arg(file)), "stderr: {error}");
    assert_eq!(fs::read(file).expect("reads unchanged file"), original);
}

#[test]
fn agents_write_ignores_inline_backticked_markers() {
    let dir = TestDir::new("inline-markers");
    let file = dir.file("README.md");
    let original = b"# Project\n\nPlace the block between `<!-- msrust:start -->` and `<!-- msrust:end -->` markers.\n".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let after = fs::read(&file).expect("reads updated file");
    assert!(after.starts_with(&original));
    let remainder =
        String::from_utf8(after[original.len()..].to_vec()).expect("appended text is UTF-8");
    assert!(remainder.starts_with("\n<!-- msrust:start -->\n"));
    assert!(remainder.ends_with("<!-- msrust:end -->\n"));
}

#[test]
fn agents_write_rejects_duplicated_markers_without_changing_file() {
    let dir = TestDir::new("duplicated");
    let two_pairs = b"<!-- msrust:start -->\nold\n<!-- msrust:end -->\n<!-- msrust:start -->\nold\n<!-- msrust:end -->\n".to_vec();
    let file = dir.file("two-pairs.md");
    fs::write(&file, &two_pairs).expect("writes seed file");
    assert_write_rejected(&file, &two_pairs, "duplicate start marker");

    let two_ends =
        b"<!-- msrust:start -->\nold\n<!-- msrust:end -->\n<!-- msrust:end -->\n".to_vec();
    let file = dir.file("two-ends.md");
    fs::write(&file, &two_ends).expect("writes seed file");
    assert_write_rejected(&file, &two_ends, "duplicate end marker");
}

#[test]
fn agents_write_rejects_end_marker_before_start() {
    let dir = TestDir::new("reversed");
    let file = dir.file("AGENTS.md");
    let original = b"<!-- msrust:end -->\nold\n<!-- msrust:start -->\n".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    assert_write_rejected(&file, &original, "end marker comes before start marker");
}

#[test]
fn agents_write_rejects_trailing_unclosed_start_marker() {
    let dir = TestDir::new("trailing-start");
    let file = dir.file("AGENTS.md");
    let original =
        b"# Agents\n\n<!-- msrust:start -->\nold\n<!-- msrust:end -->\n\n<!-- msrust:start -->\n"
            .to_vec();
    fs::write(&file, &original).expect("writes seed file");

    assert_write_rejected(&file, &original, "duplicate start marker");
}

#[test]
fn agents_write_rejects_unmatched_end_marker() {
    let dir = TestDir::new("unmatched-end");
    let file = dir.file("AGENTS.md");
    let original = b"# Agents\n\n<!-- msrust:end -->\n".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    assert_write_rejected(&file, &original, "end marker has no start marker");
}

#[cfg(unix)]
#[test]
fn agents_write_updates_symlink_target_and_keeps_symlink() {
    use std::os::unix::fs::symlink;

    let dir = TestDir::new("symlink");
    let target = dir.file("AGENTS.md");
    let link = dir.file("CLAUDE.md");
    let original = b"# Agents\n".to_vec();
    fs::write(&target, &original).expect("writes target file");
    symlink("AGENTS.md", &link).expect("creates symlink");

    let output = run(&["agents", "--write", path_arg(&link)]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");
    assert_eq!(
        stdout(&output),
        format!("Wrote agent instructions to {}\n", path_arg(&link))
    );

    let metadata = fs::symlink_metadata(&link).expect("reads symlink metadata");
    assert!(metadata.file_type().is_symlink(), "symlink was replaced");
    assert_eq!(
        fs::read_link(&link).expect("reads symlink"),
        PathBuf::from("AGENTS.md")
    );
    let after = fs::read(&target).expect("reads target file");
    assert!(after.starts_with(&original));
    let text = String::from_utf8(after).expect("target file is UTF-8");
    assert!(text.contains("<!-- msrust:start -->"));
    assert!(text.contains("<!-- msrust:end -->"));
}

#[cfg(unix)]
#[test]
fn agents_write_rejects_broken_symlink_without_touching_it() {
    use std::os::unix::fs::symlink;

    let dir = TestDir::new("broken-symlink");
    let link = dir.file("BROKEN.md");
    symlink("missing-target.md", &link).expect("creates broken symlink");

    let output = run(&["agents", "--write", path_arg(&link)]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    let error = stderr(&output);
    assert!(error.contains("cannot resolve symlink"), "stderr: {error}");
    assert!(error.contains(path_arg(&link)), "stderr: {error}");

    let metadata = fs::symlink_metadata(&link).expect("reads symlink metadata");
    assert!(
        metadata.file_type().is_symlink(),
        "broken symlink was replaced"
    );
    assert_eq!(
        fs::read_link(&link).expect("reads symlink"),
        PathBuf::from("missing-target.md")
    );
    assert!(!dir.file("missing-target.md").exists());
}

#[cfg(unix)]
#[test]
fn agents_write_preserves_existing_file_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TestDir::new("permissions");
    let file = dir.file("AGENTS.md");
    fs::write(&file, b"# Agents\n").expect("writes seed file");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("sets permissions");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stderr(&output), "");

    let mode = fs::metadata(&file)
        .expect("reads metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn agents_write_appends_after_crlf_blank_line_without_extra_separator() {
    let dir = TestDir::new("append-crlf");
    let file = dir.file("AGENTS.md");
    let original = b"# Agents\r\n\r\n".to_vec();
    fs::write(&file, &original).expect("writes seed file");

    let output = run(&["agents", "--write", path_arg(&file)]);
    assert_eq!(output.status.code(), Some(0));
    let after = fs::read(&file).expect("reads appended file");
    assert!(after.starts_with(&original));
    let remainder =
        String::from_utf8(after[original.len()..].to_vec()).expect("appended text is UTF-8");
    assert!(remainder.starts_with("<!-- msrust:start -->\n"));
    assert!(remainder.ends_with("<!-- msrust:end -->\n"));
}
