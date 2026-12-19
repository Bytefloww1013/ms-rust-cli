//! Command handlers for `msrust`.

pub mod agents;
pub mod info;
pub mod list;
pub mod search;
pub mod show;
pub mod topics;

use crate::corpus::{Corpus, Section};
use crate::error::CliError;

/// Maximum number of nearby names shown in a not-found error.
///
/// Five keeps stderr concise for agents and humans while still covering common
/// typos and close section names.
const MAX_SUGGESTIONS: usize = 5;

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

/// Quality tier for a suggestion candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatchKind {
    /// The candidate starts with the query.
    Prefix,
    /// The candidate contains the query as a substring.
    Substring,
    /// The candidate is only near the query by edit distance.
    Distance,
}

/// Ranked candidate name for suggestion lookup.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    match_kind: MatchKind,
    distance: usize,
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
    let wanted = query.trim().to_lowercase();
    let wanted_forms = name_forms(&wanted);
    let mut candidates: Vec<Candidate> = names
        .map(|name| {
            let lower = name.to_lowercase();
            let forms = name_forms(&lower);
            let (match_kind, distance) = best_match(&wanted_forms, &forms);
            Candidate {
                match_kind,
                distance,
                name,
            }
        })
        .collect();
    candidates.sort();
    candidates.truncate(MAX_SUGGESTIONS);
    candidates.into_iter().map(|item| item.name).collect()
}

/// Return the name plus its form without a trailing `-guidelines` suffix.
fn name_forms(name: &str) -> Vec<&str> {
    let mut forms = vec![name];
    if let Some(stripped) = name.strip_suffix("-guidelines")
        && !stripped.is_empty()
    {
        forms.push(stripped);
    }
    forms
}

/// Find the best match kind and edit distance across query and name forms.
fn best_match(wanted_forms: &[&str], candidate_forms: &[&str]) -> (MatchKind, usize) {
    let mut best = (MatchKind::Distance, usize::MAX);
    for wanted in wanted_forms {
        for candidate in candidate_forms {
            let distance = edit_distance(wanted, candidate);
            let kind = if !wanted.is_empty() && candidate.starts_with(wanted) {
                MatchKind::Prefix
            } else if !wanted.is_empty() && candidate.contains(wanted) {
                MatchKind::Substring
            } else {
                MatchKind::Distance
            };
            if (kind, distance) < best {
                best = (kind, distance);
            }
        }
    }
    best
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

#[cfg(test)]
mod tests {
    use super::{MAX_SUGGESTIONS, suggestions};
    use crate::corpus::corpus;

    #[test]
    fn suggestions_rank_prefix_matches_before_fuzzy_ids() {
        let ranked = suggestions(corpus(), "libraries");
        assert_eq!(
            ranked,
            [
                "libraries-ux-guidelines",
                "libraries-building-guidelines",
                "libraries-resilience-guidelines",
                "libraries-interoperability-guidelines",
                "library-guidelines",
            ]
        );
    }

    #[test]
    fn suggestions_compare_topic_slugs_without_guidelines_suffix() {
        let ranked = suggestions(corpus(), "safety-guidelines");
        assert_eq!(ranked.first().map(String::as_str), Some("safety"));
        assert_eq!(suggestions(corpus(), "  safety-guidelines  "), ranked);
    }

    #[test]
    fn suggestions_rank_substring_matches_before_fuzzy_names() {
        let ranked = suggestions(corpus(), "resil");
        assert_eq!(
            ranked.first().map(String::as_str),
            Some("libraries-resilience-guidelines")
        );
    }

    #[test]
    fn suggestions_keep_known_typo_rankings() {
        assert_eq!(
            suggestions(corpus(), "M-APP-EROR")
                .first()
                .map(String::as_str),
            Some("M-APP-ERROR")
        );
        assert_eq!(
            suggestions(corpus(), "universal-guides")
                .first()
                .map(String::as_str),
            Some("universal-guidelines")
        );
        assert!(
            suggestions(corpus(), "M-NOPE")
                .iter()
                .any(|name| name == "M-OOBE")
        );
        assert_eq!(suggestions(corpus(), "M-NOPE").len(), MAX_SUGGESTIONS);
    }
}
