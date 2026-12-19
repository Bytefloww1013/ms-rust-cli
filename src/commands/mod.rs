//! Command handlers for `msrust`.

pub mod list;
pub mod show;
pub mod topics;

use std::cmp::Reverse;

use crate::corpus::{Corpus, Section};
use crate::error::CliError;

/// Find a section by its slug, ignoring case and an optional `-guidelines` suffix.
pub(crate) fn section_by_slug<'a>(corpus: &'a Corpus, query: &str) -> Option<&'a Section> {
    let wanted = query.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    corpus.sections().iter().find(|section| {
        let slug = section.slug();
        slug == wanted || slug.strip_suffix("-guidelines") == Some(wanted.as_str())
    })
}

/// Build a not-found error with suggested ids and topic slugs.
pub(crate) fn not_found(corpus: &Corpus, query: &str) -> CliError {
    CliError::not_found(query, suggestions(corpus, query))
}

/// Build a not-found error with suggested topic slugs only.
pub(crate) fn topic_not_found(corpus: &Corpus, query: &str) -> CliError {
    CliError::topic_not_found(query, topic_suggestions(corpus, query))
}

/// Ranked candidate name for suggestion lookup.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    score: usize,
    distance: usize,
    prefix: Reverse<usize>,
    name: String,
}

/// Return up to five nearest guideline ids and section slugs for `query`.
pub(crate) fn suggestions(corpus: &Corpus, query: &str) -> Vec<String> {
    rank_names(
        corpus
            .guidelines()
            .map(|guideline| guideline.id.as_str().to_owned())
            .chain(corpus.sections().iter().map(Section::slug)),
        query,
    )
}

/// Return up to five nearest section slugs for `query`.
pub(crate) fn topic_suggestions(corpus: &Corpus, query: &str) -> Vec<String> {
    rank_names(corpus.sections().iter().map(Section::slug), query)
}

fn rank_names(names: impl Iterator<Item = String>, query: &str) -> Vec<String> {
    let wanted = query.to_lowercase();
    let mut candidates: Vec<Candidate> = names
        .map(|name| {
            let lower = name.to_lowercase();
            let prefix = common_prefix_len(&wanted, &lower);
            let distance = edit_distance(&wanted, &lower);
            Candidate {
                score: distance.saturating_sub(prefix),
                distance,
                prefix: Reverse(prefix),
                name,
            }
        })
        .collect();
    candidates.sort();
    candidates.truncate(5);
    candidates.into_iter().map(|item| item.name).collect()
}

/// Count the leading characters shared by two strings.
fn common_prefix_len(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

/// Compute the Levenshtein distance between two strings.
fn edit_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (left_index, left_char) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_char) in right.iter().enumerate() {
            let substitution = usize::from(left_char != right_char);
            current[right_index + 1] = (current[right_index] + 1)
                .min(previous[right_index + 1] + 1)
                .min(previous[right_index] + substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}
