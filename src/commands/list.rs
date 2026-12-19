//! `msrust list` command.

use crate::cli::ListArgs;
use crate::commands::{section_by_slug, topic_not_found};
use crate::corpus::{Corpus, Guideline};
use crate::error::CliError;
use crate::output::{ListEntry, Output};

/// Build the guideline list for `msrust list`.
///
/// # Errors
///
/// Returns a not-found error when `--topic` names no section.
pub fn run(args: &ListArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let entries = if let Some(topic) = &args.topic {
        let section =
            section_by_slug(corpus, topic).ok_or_else(|| topic_not_found(corpus, topic))?;
        let slug = section.slug();
        section
            .guidelines
            .iter()
            .map(|guideline| entry(&slug, guideline))
            .collect()
    } else {
        let mut entries = Vec::new();
        for section in corpus.sections() {
            let slug = section.slug();
            for guideline in &section.guidelines {
                entries.push(entry(&slug, guideline));
            }
        }
        entries
    };
    Ok(Output::List(entries))
}

fn entry(slug: &str, guideline: &Guideline) -> ListEntry {
    ListEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: slug.to_owned(),
        why: guideline.why.clone(),
    }
}
