//! `msrust agents` command.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::cli::AgentsArgs;
use crate::error::CliError;
use crate::output::Output;

/// Marker that starts the managed block in a target file.
const START_MARKER: &str = "<!-- msrust:start -->";

/// Marker that ends the managed block in a target file.
const END_MARKER: &str = "<!-- msrust:end -->";

/// Instruction block for `AGENTS.md` and `CLAUDE.md` files.
const BLOCK: &str = "\
## Microsoft Pragmatic Rust Guidelines

Use the `msrust` command to read Microsoft's Pragmatic Rust Guidelines. The guidelines are embedded in the binary, so no network access is needed.

Before you write or review Rust:

1. Run `msrust route --task \"<what you are about to do>\" --repo .` for a task, or `msrust route --file src/lib.rs` for a file, to select guidelines.
2. Read each selected guideline with `msrust show <ID>`, for example `msrust show M-APP-ERROR`.
3. Use `msrust search` for anything else, for example `msrust search <words>` or `msrust search <words> --full`.
4. Cite guideline ids, such as `M-APP-ERROR`, in review comments.
5. Prefer `--json` when parsing command output.

Commands:

- `msrust route --task \"<what you are about to do>\" --repo .` selects guidelines for a task.
- `msrust route --file src/lib.rs` selects guidelines for a file.
- `msrust show M-APP-ERROR` prints a guideline or topic by id or slug.
- `msrust search <words>` finds guidelines matching a question.
- `msrust search <words> --full` prints matching guidelines in full.
- `msrust list --topic universal` lists guideline ids, titles, and reasons.
- `msrust topics` lists topic slugs and counts.
- `msrust agents --write AGENTS.md` writes this block into a file.
- `msrust info` prints the tool version and embedded guidelines metadata.
- `msrust info --license` prints the guidelines license text.";

/// Print the agent instruction block or write it into a file.
///
/// # Errors
///
/// Returns an error when `--write` cannot read or write the target file, or
/// when the file has one marker without the other.
pub fn run(args: &AgentsArgs) -> Result<Output, CliError> {
    if let Some(path) = &args.write {
        write_block(path)?;
    }
    Ok(Output::Agents(BLOCK.to_owned()))
}

fn write_block(path: &Path) -> Result<(), CliError> {
    let updated = match fs::read(path) {
        Ok(existing) => update_existing(path, existing)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => new_file(),
        Err(error) => {
            return Err(CliError::file(format!(
                "cannot read {}: {error}",
                path.display()
            )));
        }
    };
    write_atomic(path, &updated)
}

fn new_file() -> Vec<u8> {
    let mut content = section();
    content.push(b'\n');
    content
}

fn section() -> Vec<u8> {
    format!("{START_MARKER}\n{BLOCK}\n{END_MARKER}").into_bytes()
}

fn update_existing(path: &Path, mut existing: Vec<u8>) -> Result<Vec<u8>, CliError> {
    let start_marker = START_MARKER.as_bytes();
    let end_marker = END_MARKER.as_bytes();
    if let Some(start) = find_bytes(&existing, start_marker) {
        let after_start = start + start_marker.len();
        let Some(relative_end) = find_bytes(&existing[after_start..], end_marker) else {
            return Err(CliError::file(format!(
                "cannot update {}: start marker has no end marker",
                path.display()
            )));
        };
        let end = after_start + relative_end + end_marker.len();
        existing.splice(start..end, section());
        return Ok(existing);
    }
    if find_bytes(&existing, end_marker).is_some() {
        return Err(CliError::file(format!(
            "cannot update {}: end marker has no start marker",
            path.display()
        )));
    }
    let separator: &[u8] = if existing.is_empty() || existing.ends_with(b"\n\n") {
        b""
    } else if existing.ends_with(b"\n") {
        b"\n"
    } else {
        b"\n\n"
    };
    existing.extend_from_slice(separator);
    existing.extend_from_slice(&section());
    existing.push(b'\n');
    Ok(existing)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn write_atomic(path: &Path, content: &[u8]) -> Result<(), CliError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().ok_or_else(|| {
        CliError::file(format!(
            "cannot write {}: path has no file name",
            path.display()
        ))
    })?;
    let temp_path = create_temp_file(parent, file_name, content)
        .map_err(|error| CliError::file(format!("cannot write {}: {error}", path.display())))?;
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ignored = fs::remove_file(&temp_path);
        return Err(CliError::file(format!(
            "cannot replace {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

fn create_temp_file(parent: &Path, file_name: &OsStr, content: &[u8]) -> io::Result<PathBuf> {
    let mut attempt: u32 = 0;
    loop {
        let candidate = parent.join(format!(
            ".{}.msrust-{}-{attempt}.tmp",
            file_name.to_string_lossy(),
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                if let Err(error) = file.write_all(content).and_then(|()| file.flush()) {
                    drop(file);
                    let _ignored = fs::remove_file(&candidate);
                    return Err(error);
                }
                return Ok(candidate);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                attempt = attempt.wrapping_add(1);
            }
            Err(error) => return Err(error),
        }
    }
}
