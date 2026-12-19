//! `msrust topics` command.

use crate::cli::TopicsArgs;
use crate::corpus::Corpus;
use crate::error::CliError;
use crate::output::{Output, TopicEntry};

/// Build the section list for `msrust topics`.
///
/// # Errors
///
/// This command has no failure cases after argument parsing.
pub fn run(_args: &TopicsArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let entries = corpus
        .sections()
        .iter()
        .map(|section| TopicEntry {
            slug: section.slug(),
            title: section.title.clone(),
            count: section.guidelines.len(),
        })
        .collect();
    Ok(Output::Topics(entries))
}
