//! `msrust route` command.

use std::io::{self, Write as _};

use crate::cli::RouteArgs;
use crate::corpus::Corpus;
use crate::error::CliError;
use crate::output::Output;
use crate::route::{MAX_RS_FILES, RouteRequest, route};

/// Build the ordered route entries for `msrust route`.
///
/// # Errors
///
/// Returns a file error when a `--file` path cannot be read or when a `--repo`
/// path is missing, not a directory, or cannot be scanned.
pub fn run(args: &RouteArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let mut request = RouteRequest::new(args.task.clone(), args.files.clone(), args.repo.clone());
    request.expand = args.expand;
    let result = route(corpus, &request)?;
    for warning in &result.warnings {
        write_stderr(&format!("msrust route: {warning}"));
    }
    if result.truncated_rs_files {
        write_stderr(&format!(
            "msrust route: stopped scanning .rs files after {MAX_RS_FILES} files"
        ));
    }
    let task_only = args.task.is_some() && args.files.is_empty() && args.repo.is_none();
    let has_selected =
        result.entries.iter().any(|entry| !entry.baseline) || !result.topics.is_empty();
    if task_only && !has_selected {
        write_stderr("msrust route: no guidelines match the task");
    }
    Ok(Output::Route {
        entries: result.entries,
        topics: result.topics,
    })
}

/// Write one warning line to stderr and ignore a closed or full stream.
fn write_stderr(message: &str) {
    let mut stderr = io::stderr().lock();
    let _ignored = writeln!(stderr, "{message}").and_then(|()| stderr.flush());
}
