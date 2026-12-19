//! `msrust info` command.

use crate::cli::InfoArgs;
use crate::corpus::GUIDELINES_TEXT;
use crate::error::CliError;
use crate::output::{InfoEntry, Output};

/// License text for the embedded guidelines.
const LICENSE: &str = include_str!("../../guidelines/LICENSE");

/// SHA-256 digest of the embedded guidelines text.
const GUIDELINES_SHA256: &str = include_str!("../../guidelines/all.txt.sha256");

/// Prefix of the upstream generation date line.
const GENERATED_PREFIX: &str = "It was last generated on: ";

/// Build the version and embedded guidelines metadata for `msrust info`.
///
/// # Errors
///
/// This command has no failure cases after argument parsing.
pub fn run(args: &InfoArgs) -> Result<Output, CliError> {
    if args.license {
        return Ok(Output::License(LICENSE.trim_end().to_owned()));
    }
    Ok(Output::Info(InfoEntry {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        guidelines_sha256: GUIDELINES_SHA256.trim().to_owned(),
        guidelines_date: guidelines_date().to_owned(),
    }))
}

fn guidelines_date() -> &'static str {
    GUIDELINES_TEXT
        .lines()
        .find_map(|line| line.strip_prefix(GENERATED_PREFIX))
        .map_or("unknown", str::trim)
}
