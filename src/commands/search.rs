//! `msrust search` command.

use crate::cli::SearchArgs;
use crate::commands::{section_by_slug, topic_not_found};
use crate::corpus::{Corpus, Guideline, Section};
use crate::error::CliError;
use crate::output::{Output, SearchEntry};
use crate::search::{SearchOptions, search};

/// Build the ranked search entries for `msrust search`.
///
/// # Errors
///
/// Returns a not-found error when `--topic` names no section or when no
/// guideline matches the query.
pub fn run(args: &SearchArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let topic = match &args.topic {
        Some(topic) => {
            let section =
                section_by_slug(corpus, topic).ok_or_else(|| topic_not_found(corpus, topic))?;
            Some(section.slug())
        }
        None => None,
    };
    let query = args.words.join(" ");
    let options = SearchOptions {
        limit: args.limit,
        topic,
    };
    let hits = search(corpus, &query, &options);
    if hits.is_empty() {
        return Err(CliError::no_hits(query));
    }
    let entries = hits
        .into_iter()
        .map(|hit| entry(corpus, hit.guideline, hit.score, args.full))
        .collect();
    Ok(Output::Search(entries))
}

fn entry(corpus: &Corpus, guideline: &Guideline, score: f64, full: bool) -> SearchEntry {
    SearchEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: section_slug(corpus, &guideline.section),
        why: guideline.why.clone(),
        score,
        body: full.then(|| guideline.body.clone()),
        version: guideline.version.clone(),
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
