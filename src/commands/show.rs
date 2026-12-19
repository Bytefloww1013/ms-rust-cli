//! `msrust show` command.

use crate::cli::ShowArgs;
use crate::commands::{not_found, section_by_slug};
use crate::corpus::{Corpus, Guideline, Section};
use crate::error::CliError;
use crate::output::{Output, ShowEntry};

/// Build the full guideline entries for `msrust show`.
///
/// # Errors
///
/// Returns a not-found error when an argument is neither a guideline id nor
/// a topic slug.
pub fn run(args: &ShowArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let mut entries = Vec::new();
    for target in &args.targets {
        if let Some(guideline) = corpus.guideline(target) {
            entries.push(entry(corpus, guideline));
        } else if let Some(section) = section_by_slug(corpus, target) {
            for guideline in &section.guidelines {
                entries.push(entry(corpus, guideline));
            }
        } else {
            return Err(not_found(corpus, target));
        }
    }
    Ok(Output::Show(entries))
}

fn entry(corpus: &Corpus, guideline: &Guideline) -> ShowEntry {
    ShowEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: section_slug(corpus, &guideline.section),
        why: guideline.why.clone(),
        version: guideline.version.clone(),
        body: guideline.body.clone(),
    }
}

fn section_slug(corpus: &Corpus, title: &str) -> String {
    corpus
        .sections()
        .iter()
        .find(|section| section.title == title)
        .map(Section::slug)
        .unwrap_or_default()
}
