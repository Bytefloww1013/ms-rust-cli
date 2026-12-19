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
            let section = section_slug(corpus, &guideline.section);
            entries.push(entry(guideline, &section));
        } else if let Some(section) = section_by_slug(corpus, target) {
            let slug = section.slug();
            for guideline in &section.guidelines {
                entries.push(entry(guideline, &slug));
            }
        } else {
            return Err(not_found(corpus, target));
        }
    }
    Ok(Output::Show(entries))
}

fn entry(guideline: &Guideline, section: &str) -> ShowEntry {
    ShowEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: section.to_owned(),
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
        .expect("guideline section exists in corpus")
}
