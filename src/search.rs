//! Full-text search over the embedded guidelines corpus.
//!
//! The module tokenizes and stems guideline fields, weights matches by field,
//! and returns deterministic ranked hits. It uses the standard library only and
//! does not depend on command-line parsing or output rendering.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::corpus::{Corpus, Guideline, GuidelineId};

/// Default maximum number of search hits.
pub const DEFAULT_LIMIT: usize = 10;

// Field weights and BM25 saturation are tuned so repeated matches in a weaker
// field cannot outrank a single match in a stronger one. `saturated_tf` rises
// toward `K1 + 1.0 = 2.2` as a term count grows, so each field's contribution
// for one term is capped at `weight * 2.2`: title 17.6, why 6.6, body 2.2.
// `TITLE_WEIGHT (8.0) > WHY_WEIGHT * 2.2 (6.6)` and
// `WHY_WEIGHT (3.0) > BODY_WEIGHT * 2.2 (2.2)` prevent repeated body or `<why>`
// hits from outranking a single title match. If `K1` rises above
// `TITLE_WEIGHT / WHY_WEIGHT - 1.0` (~1.67) or either weight drops, retune the
// weights to keep those inequalities; `ID_WEIGHT (10.0) > TITLE_WEIGHT (8.0)`
// keeps one id match ahead of one title match. `K1 = 1.2` is the standard BM25
// saturation value and damps long repetition without hiding a match.
const ID_WEIGHT: f64 = 10.0;
const TITLE_WEIGHT: f64 = 8.0;
const WHY_WEIGHT: f64 = 3.0;
const BODY_WEIGHT: f64 = 1.0;
const K1: f64 = 1.2;

/// English words ignored during tokenization.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "been", "being", "but", "by", "can", "could", "did",
    "do", "does", "for", "from", "had", "has", "have", "he", "her", "his", "i", "if", "in", "into",
    "is", "it", "its", "may", "me", "might", "must", "my", "no", "not", "of", "on", "or", "our",
    "she", "should", "so", "than", "that", "the", "their", "them", "then", "there", "these",
    "they", "this", "those", "to", "us", "was", "we", "were", "what", "when", "where", "which",
    "who", "will", "with", "would", "you", "your",
];

static INDEX: LazyLock<SearchIndex> = LazyLock::new(|| SearchIndex::build(crate::corpus::corpus()));

/// Options controlling a guideline search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    /// Maximum number of hits to return.
    pub limit: usize,
    /// Optional section slug to restrict the search to.
    pub topic: Option<String>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: DEFAULT_LIMIT,
            topic: None,
        }
    }
}

/// One ranked guideline match from [`search`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit<'a> {
    /// Matched guideline, borrowed from the searched corpus.
    pub guideline: &'a Guideline,
    /// Relevance score; higher scores rank first, except that exact id
    /// matches rank first whatever their score.
    pub score: f64,
}

/// Search `corpus` for guidelines matching `query`, best first.
///
/// Matching ignores case and applies a simple suffix stemmer to both the query
/// and the indexed fields. A match in the id or title weighs more than a match
/// in `<why>`, which weighs more than a match in the body. Ties break by
/// upstream corpus order. A query word equal to a guideline id puts that
/// guideline first, ahead of relevance order: words starting with `M-`, words
/// containing a hyphen, and the only word of a single-word query are matched as
/// ids, with or without the `M-` prefix.
///
/// # Examples
///
/// ```
/// use ms_rust_cli::corpus::corpus;
/// use ms_rust_cli::search::{SearchOptions, search};
///
/// let hits = search(corpus(), "unsafe", &SearchOptions::default());
/// assert_eq!(
///     hits.first().map(|hit| hit.guideline.id.as_str()),
///     Some("M-UNSAFE")
/// );
/// ```
#[must_use]
pub fn search<'a>(corpus: &'a Corpus, query: &str, options: &SearchOptions) -> Vec<Hit<'a>> {
    let local_index =
        (!std::ptr::eq(corpus, crate::corpus::corpus())).then(|| SearchIndex::build(corpus));
    let index = local_index.as_ref().unwrap_or(&INDEX);

    let terms = query_terms(query);
    let exact_ids = exact_id_matches(query);

    let mut hits: Vec<(usize, &Guideline, f64, bool)> = Vec::new();
    let mut doc_index = 0;
    for section in corpus.sections() {
        let section_matches = options
            .topic
            .as_deref()
            .is_none_or(|topic| section.slug_matches(topic));
        for guideline in &section.guidelines {
            let order = doc_index;
            let entry = index.entries.get(doc_index);
            doc_index += 1;
            if !section_matches {
                continue;
            }
            let Some(entry) = entry else {
                continue;
            };
            let score: f64 = terms
                .iter()
                .map(|term| entry.score(term) * index.idf(term))
                .sum();
            let is_exact = exact_ids.contains(&guideline.id);
            if is_exact || score > 0.0 {
                hits.push((order, guideline, score, is_exact));
            }
        }
    }

    hits.sort_by(|left, right| {
        right
            .3
            .cmp(&left.3)
            .then_with(|| right.2.total_cmp(&left.2))
            .then_with(|| left.0.cmp(&right.0))
    });
    hits.truncate(options.limit);
    hits.into_iter()
        .map(|(_, guideline, score, _)| Hit { guideline, score })
        .collect()
}

/// Precomputed term counts for every guideline in a corpus.
#[derive(Debug)]
struct SearchIndex {
    /// Indexed guidelines in upstream order.
    entries: Vec<IndexedGuideline>,
    /// Number of guidelines in the indexed corpus.
    doc_count: usize,
    /// Number of guidelines that contain each stemmed term in any field.
    df: HashMap<String, usize>,
}

impl SearchIndex {
    /// Build an index from `corpus`.
    fn build(corpus: &Corpus) -> Self {
        let mut entries = Vec::new();
        let mut df: HashMap<String, usize> = HashMap::new();
        let mut doc_count = 0;
        for guideline in corpus.guidelines() {
            let entry = IndexedGuideline::from_guideline(guideline);
            {
                let mut seen: HashSet<&str> = HashSet::new();
                for field in [&entry.id, &entry.title, &entry.why, &entry.body] {
                    seen.extend(field.keys().map(String::as_str));
                }
                for term in seen {
                    *df.entry(term.to_owned()).or_insert(0) += 1;
                }
            }
            entries.push(entry);
            doc_count += 1;
        }
        Self {
            entries,
            doc_count,
            df,
        }
    }

    /// Return the BM25 inverse document frequency for one stemmed term.
    fn idf(&self, term: &str) -> f64 {
        let Some(&df) = self.df.get(term) else {
            return 0.0;
        };
        let n = count_as_f64(self.doc_count);
        let df = count_as_f64(df);
        ((n - df + 0.5) / (df + 0.5) + 1.0).ln()
    }
}

/// Term counts for one guideline, split by field.
#[derive(Debug)]
struct IndexedGuideline {
    /// Term counts from the guideline id.
    id: HashMap<String, usize>,
    /// Term counts from the guideline title.
    title: HashMap<String, usize>,
    /// Term counts from the `<why>` text.
    why: HashMap<String, usize>,
    /// Term counts from the body.
    body: HashMap<String, usize>,
}

impl IndexedGuideline {
    /// Index one guideline.
    fn from_guideline(guideline: &Guideline) -> Self {
        Self {
            id: term_counts(guideline.id.as_str()),
            title: term_counts(&guideline.title),
            why: term_counts(&guideline.why),
            body: term_counts(&guideline.body),
        }
    }

    /// Return `true` when any indexed field contains stemmed `term`.
    fn contains(&self, term: &str) -> bool {
        self.id.contains_key(term)
            || self.title.contains_key(term)
            || self.why.contains_key(term)
            || self.body.contains_key(term)
    }

    /// Return the weighted term-frequency score for one query term before IDF.
    fn score(&self, term: &str) -> f64 {
        field_score(&self.id, term, ID_WEIGHT)
            + field_score(&self.title, term, TITLE_WEIGHT)
            + field_score(&self.why, term, WHY_WEIGHT)
            + field_score(&self.body, term, BODY_WEIGHT)
    }
}

/// Score one term in one field with saturated term frequency.
fn field_score(field: &HashMap<String, usize>, term: &str, weight: f64) -> f64 {
    field
        .get(term)
        .map_or(0.0, |&count| weight * saturated_tf(count))
}

/// Saturate term frequency so repeated body matches stay below field weights.
fn saturated_tf(count: usize) -> f64 {
    let count = count_as_f64(count);
    count * (K1 + 1.0) / (count + K1)
}

/// Convert a term count to `f64` without a lossy cast lint.
fn count_as_f64(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// Count stemmed terms in `text`.
fn term_counts(text: &str) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for term in tokenize(text) {
        *counts.entry(term).or_insert(0) += 1;
    }
    counts
}

/// Return query words that matched `guideline`, in first-seen lowercase form.
///
/// Reuses [`STOP_WORDS`], [`tokenize`], [`stem`], and [`exact_id_matches`] so
/// callers explain the same matches that [`search`] scored.
pub(crate) fn matched_query_words(query: &str, guideline: &Guideline) -> Vec<String> {
    let indexed = IndexedGuideline::from_guideline(guideline);
    let exact_ids = exact_id_matches(query);
    let single_word = exact_id_words(query).len() == 1;
    let is_exact_guideline = exact_ids.contains(&guideline.id);

    let mut matched = Vec::new();
    for raw in query.split_whitespace() {
        let id_word = trim_id_word(raw);
        if is_exact_guideline
            && is_exact_id_candidate(id_word, single_word)
            && GuidelineId::parse(id_word).as_ref() == Some(&guideline.id)
        {
            let lower = id_word.to_lowercase();
            if !matched.contains(&lower) {
                matched.push(lower);
            }
            continue;
        }
        for token in raw_tokens(raw) {
            if indexed.contains(&stem(&token)) && !matched.contains(&token) {
                matched.push(token);
            }
        }
    }
    matched
}

/// Tokenize and filter `text` into lowercase unstemmed terms.
fn raw_tokens(text: &str) -> Vec<String> {
    let lowered = text.to_lowercase();
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in lowered.chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            push_raw_token(&mut tokens, &current);
            current.clear();
        }
    }
    if !current.is_empty() {
        push_raw_token(&mut tokens, &current);
    }
    tokens
}

/// Filter one raw token and append it when it is not short or a stop word.
fn push_raw_token(tokens: &mut Vec<String>, raw: &str) {
    if raw.chars().count() < 2 || STOP_WORDS.contains(&raw) {
        return;
    }
    tokens.push(raw.to_owned());
}

/// Tokenize, filter, and stem `text`.
fn tokenize(text: &str) -> Vec<String> {
    raw_tokens(text)
        .into_iter()
        .map(|token| stem(&token))
        .collect()
}

/// Return unique stemmed query terms in first-seen order.
fn query_terms(query: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    for term in tokenize(query) {
        if seen.insert(term.clone()) {
            terms.push(term);
        }
    }
    terms
}

/// Return every guideline id named by an exact query word.
///
/// A bare word without `M-` or a hyphen counts only when it is the sole word
/// of the query, so ids such as `unsafe` do not pin a guideline above stronger
/// multi-word matches.
pub(crate) fn exact_id_matches(query: &str) -> HashSet<GuidelineId> {
    let words = exact_id_words(query);
    let single_word = words.len() == 1;
    words
        .into_iter()
        .filter(|word| is_exact_id_candidate(word, single_word))
        .filter_map(GuidelineId::parse)
        .collect()
}

/// Split `query` into non-empty words trimmed to ASCII id characters.
fn exact_id_words(query: &str) -> Vec<&str> {
    query
        .split_whitespace()
        .map(trim_id_word)
        .filter(|word| !word.is_empty())
        .collect()
}

/// Trim non-id punctuation from both ends of a query word.
pub(crate) fn trim_id_word(word: &str) -> &str {
    word.trim_matches(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '-'))
}

/// Return `true` when `word` is eligible to match as an exact guideline id.
fn is_exact_id_candidate(word: &str, single_word: bool) -> bool {
    single_word
        || word.contains('-')
        || word
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("m-"))
}

/// Irregular stems that the suffix rules would split from related forms.
///
/// The plural rule turns `alias` into `alia` while `aliases` reaches `alias`.
/// The `ing` rule turns `panicking` into `panick`, away from `panic`.
const IRREGULAR_STEMS: &[(&str, &str)] = &[("alias", "alias"), ("panicking", "panic")];

/// Strip simple English plural, `ing`, and `ed` suffixes and normalize silent `e`.
fn stem(token: &str) -> String {
    if let Some((_, irregular)) = IRREGULAR_STEMS.iter().find(|(word, _)| *word == token) {
        return (*irregular).to_owned();
    }
    let mut stem = token;
    if stem.ends_with("ies") && stem.len() > 4 {
        let mut result = String::with_capacity(stem.len());
        result.push_str(&stem[..stem.len() - 3]);
        result.push('y');
        return result;
    }
    if stem.ends_with("sses")
        || stem.ends_with("xes")
        || stem.ends_with("zes")
        || stem.ends_with("ches")
        || stem.ends_with("shes")
    {
        stem = &stem[..stem.len() - 2];
    } else if stem.ends_with('s') && !stem.ends_with("ss") && stem.len() > 3 {
        stem = &stem[..stem.len() - 1];
    }
    let stem = if let Some(base) = stem.strip_suffix("ing")
        && base.len() > 2
    {
        collapse_doubled_consonant(base)
    } else if let Some(base) = stem.strip_suffix("ed")
        && base.len() > 2
    {
        collapse_doubled_consonant(base)
    } else {
        stem
    };
    if let Some(base) = stem.strip_suffix('e')
        && stem.len() > 3
        && !stem.ends_with("ee")
    {
        return base.to_owned();
    }
    stem.to_owned()
}

/// Collapse a trailing doubled consonant except `l`, `s`, and `z`.
fn collapse_doubled_consonant(stem: &str) -> &str {
    let bytes = stem.as_bytes();
    if bytes.len() < 2 {
        return stem;
    }
    let last = bytes[bytes.len() - 1].to_ascii_lowercase();
    let previous = bytes[bytes.len() - 2].to_ascii_lowercase();
    let is_doubled_consonant = last == previous
        && last.is_ascii_alphabetic()
        && !matches!(last, b'a' | b'e' | b'i' | b'o' | b'u' | b'l' | b's' | b'z');
    if is_doubled_consonant {
        &stem[..stem.len() - 1]
    } else {
        stem
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchOptions, search, stem, tokenize};
    use crate::corpus::Corpus;

    #[test]
    fn tokenizer_lowercases_stems_and_drops_stop_words() {
        assert_eq!(
            tokenize("Panics, errors and HANDLING the libraries"),
            ["panic", "error", "handl", "library"]
        );
        assert_eq!(tokenize("the and of"), [] as [String; 0]);
    }

    #[test]
    fn stemmer_handles_simple_plurals_and_verb_suffixes() {
        assert_eq!(stem("panics"), "panic");
        assert_eq!(stem("libraries"), "library");
        assert_eq!(stem("boxes"), "box");
        assert_eq!(stem("classes"), "class");
        assert_eq!(stem("handling"), "handl");
        assert_eq!(stem("handled"), "handl");
    }

    #[test]
    fn stemmer_keeps_alias_like_its_plural() {
        assert_eq!(stem("alias"), "alias");
        assert_eq!(stem("aliases"), "alias");
    }

    #[test]
    fn stemmer_maps_panicking_to_panic() {
        assert_eq!(stem("panicking"), "panic");
    }

    #[test]
    fn stemmer_collapses_doubled_consonants_and_silent_e() {
        assert_eq!(stem("logging"), "log");
        assert_eq!(stem("logging"), stem("log"));
        assert_eq!(stem("naming"), "nam");
        assert_eq!(stem("naming"), stem("names"));
        assert_eq!(stem("handling"), stem("handle"));
        assert_eq!(stem("cloning"), "clon");
        assert_eq!(stem("cloning"), stem("clone"));
        assert_eq!(stem("use"), "use");
    }

    #[test]
    fn search_weights_title_above_why_above_body() {
        let parsed = Corpus::parse(
            "\
# Test

---

# Section

## Body rule (M-BODY) { #M-BODY }

<why>unrelated reason</why>

Body mentions gadget gadget gadget gadget gadget.

## Why rule (M-WHY) { #M-WHY }

<why>gadget gadget gadget gadget gadget reason</why>

Body mentions nothing.

## Title gadget (M-TITLE) { #M-TITLE }

<why>unrelated reason</why>

Body mentions nothing.

## Unrelated id title (M-GADGET-EXTRA) { #M-GADGET-EXTRA }

<why>unrelated reason</why>

Body mentions nothing.
",
        );
        let hits = search(&parsed, "gadget", &SearchOptions::default());
        let ids: Vec<&str> = hits.iter().map(|hit| hit.guideline.id.as_str()).collect();
        assert_eq!(ids, ["M-GADGET-EXTRA", "M-TITLE", "M-WHY", "M-BODY"]);
    }

    #[test]
    fn search_ties_keep_upstream_order_and_respect_limit() {
        let parsed = Corpus::parse(
            "\
# Test

---

# Section

## Shared rule (M-FIRST) { #M-FIRST }

<why>same reason</why>

Same body text.

## Shared rule (M-SECOND) { #M-SECOND }

<why>same reason</why>

Same body text.
",
        );
        let all = search(&parsed, "shared", &SearchOptions::default());
        let ids: Vec<&str> = all.iter().map(|hit| hit.guideline.id.as_str()).collect();
        assert_eq!(ids, ["M-FIRST", "M-SECOND"]);

        let limited = search(
            &parsed,
            "shared",
            &SearchOptions {
                limit: 1,
                topic: None,
            },
        );
        let limited_ids: Vec<&str> = limited
            .iter()
            .map(|hit| hit.guideline.id.as_str())
            .collect();
        assert_eq!(limited_ids, ["M-FIRST"]);
    }

    #[test]
    fn search_topic_limits_candidates_and_exact_id_ranks_first() {
        let parsed = Corpus::parse(
            "\
# Test

---

# Alpha

## First rule (M-FIRST) { #M-FIRST }

<why>shared reason</why>

Shared body.

# Beta

## Second rule (M-SECOND) { #M-SECOND }

<why>shared reason</why>

Shared body.
",
        );
        let hits = search(
            &parsed,
            "shared",
            &SearchOptions {
                limit: 10,
                topic: Some("beta".to_owned()),
            },
        );
        let ids: Vec<&str> = hits.iter().map(|hit| hit.guideline.id.as_str()).collect();
        assert_eq!(ids, ["M-SECOND"]);

        let exact = search(&parsed, "m-first shared", &SearchOptions::default());
        let exact_ids: Vec<&str> = exact.iter().map(|hit| hit.guideline.id.as_str()).collect();
        assert_eq!(exact_ids, ["M-FIRST", "M-SECOND"]);
    }
}
