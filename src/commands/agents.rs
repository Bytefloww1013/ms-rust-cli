//! `msrust agents` command.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::ops::Range;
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

1. Run `msrust route --task \"<what you are about to do>\" --repo .` for a task, or `msrust route --file src/lib.rs` for a file. It lists selected guidelines, selected topics (whole sections), and universal baseline guidelines.
2. Read each selected guideline with `msrust show <ID>`, for example `msrust show M-APP-ERROR`.
3. Browse each selected topic with `msrust list --topic <slug>`, or print it in full with `msrust show <slug>`.
4. Use `msrust search` for anything else, for example `msrust search <words>` or `msrust search <words> --full`.
5. Cite guideline ids, such as `M-APP-ERROR`, in review comments.
6. Prefer `--json` when parsing command output.

Commands:

- `msrust route --task \"<what you are about to do>\" --repo .` selects guidelines, topics, and baseline entries.
- `msrust route --file src/lib.rs` selects guidelines and topics for a file.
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
/// Returns an error when `--write` cannot resolve a symlink, read or write the
/// target file, or find zero or one ordered pair of markers in an existing
/// file.
pub fn run(args: &AgentsArgs) -> Result<Output, CliError> {
    if let Some(path) = &args.write {
        write_block(path)?;
        return Ok(Output::Written(path.display().to_string()));
    }
    Ok(Output::Agents(BLOCK.to_owned()))
}

fn write_block(path: &Path) -> Result<(), CliError> {
    let target = resolve_target(path)?;
    let updated = match fs::read(&target) {
        Ok(existing) => update_existing(path, existing)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => new_file(),
        Err(error) => {
            let message = format!("cannot read {}: {error}", path.display());
            return Err(CliError::file_io(message, error));
        }
    };
    write_atomic(&target, path, &updated)
}

fn resolve_target(path: &Path) -> Result<PathBuf, CliError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            fs::canonicalize(path).map_err(|error| {
                let message = format!("cannot resolve symlink {}: {error}", path.display());
                CliError::file_io(message, error)
            })
        }
        Ok(_) => Ok(path.to_path_buf()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.to_path_buf()),
        Err(error) => {
            let message = format!("cannot inspect {}: {error}", path.display());
            Err(CliError::file_io(message, error))
        }
    }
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
    let starts = marker_spans(&existing, START_MARKER.as_bytes());
    let ends = marker_spans(&existing, END_MARKER.as_bytes());
    match (starts.as_slice(), ends.as_slice()) {
        ([], []) => {
            let separator: &[u8] = if existing.is_empty()
                || existing.ends_with(b"\n\n")
                || existing.ends_with(b"\r\n\r\n")
            {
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
        ([start], [end]) if start.start < end.start => {
            existing.splice(start.start..end.end, section());
            Ok(existing)
        }
        _ => Err(marker_error(path, &starts, &ends)),
    }
}

fn marker_spans(content: &[u8], marker: &[u8]) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut line_start = 0;
    while line_start < content.len() {
        let newline = content[line_start..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|offset| line_start + offset);
        let line_end = newline.unwrap_or(content.len());
        let content_end = if line_end > line_start && content[line_end - 1] == b'\r' {
            line_end - 1
        } else {
            line_end
        };
        if &content[line_start..content_end] == marker {
            spans.push(line_start..content_end);
        }
        match newline {
            Some(index) => line_start = index + 1,
            None => break,
        }
    }
    spans
}

fn marker_error(path: &Path, starts: &[Range<usize>], ends: &[Range<usize>]) -> CliError {
    let problem = if starts.len() > 1 {
        "duplicate start marker"
    } else if ends.len() > 1 {
        "duplicate end marker"
    } else if !starts.is_empty() && ends.is_empty() {
        "start marker has no end marker"
    } else if starts.is_empty() && !ends.is_empty() {
        "end marker has no start marker"
    } else {
        "end marker comes before start marker"
    };
    CliError::file(format!("cannot update {}: {problem}", path.display()))
}

fn write_atomic(target: &Path, path: &Path, content: &[u8]) -> Result<(), CliError> {
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = target.file_name().ok_or_else(|| {
        CliError::file(format!(
            "cannot write {}: path has no file name",
            path.display()
        ))
    })?;
    let permissions = match fs::metadata(target) {
        Ok(metadata) => Some(metadata.permissions()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            let message = format!("cannot inspect {}: {error}", path.display());
            return Err(CliError::file_io(message, error));
        }
    };
    let temp_path =
        create_temp_file(parent, file_name, content, permissions.as_ref()).map_err(|error| {
            let message = format!("cannot write {}: {error}", path.display());
            CliError::file_io(message, error)
        })?;
    if let Err(error) = fs::rename(&temp_path, target) {
        let _ignored = fs::remove_file(&temp_path);
        let message = format!("cannot replace {}: {error}", path.display());
        return Err(CliError::file_io(message, error));
    }
    Ok(())
}

fn create_temp_file(
    parent: &Path,
    file_name: &OsStr,
    content: &[u8],
    permissions: Option<&fs::Permissions>,
) -> io::Result<PathBuf> {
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
                let result = file
                    .write_all(content)
                    .and_then(|()| file.flush())
                    .and_then(|()| match permissions {
                        Some(permissions) => file.set_permissions(permissions.clone()),
                        None => Ok(()),
                    });
                if let Err(error) = result {
                    drop(file);
                    let _ignored = fs::remove_file(&candidate);
                    return Err(error);
                }
                drop(file);
                return Ok(candidate);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                attempt = attempt.wrapping_add(1);
            }
            Err(error) => return Err(error),
        }
    }
}
