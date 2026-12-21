//! Full-text search over the embedded guidelines corpus.
//!
//! The module tokenizes and stems guideline fields, weights matches by field,
//! and returns deterministic ranked hits. It uses the standard library only and
//! does not depend on command-line parsing or output rendering.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::corpus::{Corpus, Guideline, GuidelineId};

mod task;

pub(crate) use task::task_matches;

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

/// Minimum score fraction of the top task hit required to keep a hit.
///
/// Guideline ids that the task names are exempt from the floor but still count
/// as the top hit, so naming an id does not lower the floor for the other hits.
///
/// Chosen from the ten-task check: `0.4` keeps related multi-hit groups such
/// as `M-LOG-OVERHEAD` (0.49) and `M-LOG-NOT-PRINT` (0.42) for `"add logging
/// to the http client"` and `M-PANIC-ON-BUG` (0.56) for `"managing errors in
/// libraries"`, while dropping weak tail hits such as `M-OOBE` (0.32),
/// `M-CARGO-WORKSPACE` (0.16), and `M-UNSOUND` (0.10).
const TASK_SCORE_RATIO: f64 = 0.4;

/// Minimum score fraction of the top hit required to keep a hit for the task
/// words outside the guideline ids that the task names.
///
/// These words get their own search, so the high score of a named id does not
/// set their floor. The ratio is stricter than [`TASK_SCORE_RATIO`]. For
/// `"set target-cpu for release builds"`, the words `for release builds` score
/// `M-BUILD-RESULT` at 46.69 and `M-SHRINK-TO-FIT` at 18.97, a fraction of
/// 0.41, so `0.4` would select `M-SHRINK-TO-FIT`. `0.5` sets the floor at 23.34
/// and drops it. For `"static-verification for unsafe code"`, `0.5` still
/// keeps `M-UNSAFE`, the top hit, and `M-UNSAFE-IMPLIES-UB` at 0.98 of it.
/// The cost is some secondary hits that `0.4` keeps: for
/// `"M-STATIC-VERIFICATION add logging to the http client"`, `0.5` drops
/// `M-LOG-OVERHEAD` (0.49) and `M-LOG-NOT-PRINT` (0.42).
const TASK_LEFTOVER_SCORE_RATIO: f64 = 0.5;

/// Minimum absolute search score required to keep a task hit.
///
/// In this 90-guideline corpus a single body match scores at most about 4.1
/// (`BODY_WEIGHT * idf(df=1)`), and repeated body hits on rare terms (`miri`,
/// `ohno`, `tracing`, `mock`, `clippy`) score 6.08 to 6.59. A single `<why>`
/// match clears `6.0` only for a word in at most 11 guidelines, and a single
/// title match only for a word in at most 42. Setting the floor at `6.0` drops
/// body-only noise such as `"add a CLI flag"` (`M-TEST-UTIL` at 4.94,
/// `M-LOG-NOT-PRINT` at 4.11) while keeping those rare-term matches.
const TASK_MIN_SCORE: f64 = 6.0;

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

/// One guideline selected from free-form task text with its Match Provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskMatch<'a> {
    /// Matched guideline from the searched corpus.
    pub(crate) guideline: &'a Guideline,
    /// Explanation of why the guideline was selected.
    pub(crate) provenance: MatchProvenance,
}

/// Explanation of why a Task Match was selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatchProvenance {
    /// Whether the task named the guideline id directly.
    pub(crate) exact_id: bool,
    /// Query words that matched the guideline, in first-seen lowercase form.
    pub(crate) words: Vec<String>,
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
    let query = Query::parse(query);
    with_index(corpus, |index| {
        index
            .rank(corpus, &query, options.topic.as_deref(), options.limit)
            .into_iter()
            .map(|ranked| Hit {
                guideline: ranked.guideline,
                score: ranked.score,
            })
            .collect()
    })
}

/// Run `inspect` with the cached embedded index or a temporary index for `corpus`.
fn with_index<T>(corpus: &Corpus, inspect: impl FnOnce(&SearchIndex) -> T) -> T {
    let local_index =
        (!std::ptr::eq(corpus, crate::corpus::corpus())).then(|| SearchIndex::build(corpus));
    let index = local_index.as_ref().unwrap_or(&INDEX);
    inspect(index)
}

/// Structured query exact ids and scored terms evaluated by [`SearchIndex`].
#[derive(Debug, Default)]
struct Query {
    /// Unique stemmed terms in first-seen order.
    terms: Vec<String>,
    /// Guideline ids named directly by the query.
    exact_ids: HashSet<GuidelineId>,
    /// Whether the id-matching words reduced to one word, which lets a bare
    /// word name a guideline id.
    single_word: bool,
}

impl Query {
    /// Build a structured query from free-form `text`.
    fn parse(text: &str) -> Self {
        Self::from_words(text.split_whitespace(), text.split_whitespace())
    }

    /// Build a structured query from `id_words` and `scored_words`.
    fn from_words<'a, 'b>(
        id_words: impl IntoIterator<Item = &'a str>,
        scored_words: impl IntoIterator<Item = &'b str>,
    ) -> Self {
        let id_words: Vec<&str> = id_words
            .into_iter()
            .map(trim_id_punctuation)
            .filter(|word| !word.is_empty())
            .collect();
        let single_word = id_words.len() == 1;
        let exact_ids = id_words
            .into_iter()
            .filter(|word| is_exact_id_candidate(word, single_word))
            .filter_map(GuidelineId::parse)
            .collect();
        Self {
            terms: query_terms(scored_words),
            exact_ids,
            single_word,
        }
    }
}

/// One scored search candidate and the index position of its entry.
#[derive(Debug)]
struct RankedMatch<'a> {
    /// Index into [`SearchIndex::entries`] and upstream corpus order.
    index: usize,
    /// Matched guideline.
    guideline: &'a Guideline,
    /// Relevance score; higher ranks first except for exact id matches.
    score: f64,
    /// Whether the query named `guideline` by exact id.
    exact_id: bool,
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

    /// Rank guidelines matching `query` in `corpus`, best first.
    fn rank<'a>(
        &self,
        corpus: &'a Corpus,
        query: &Query,
        topic: Option<&str>,
        limit: usize,
    ) -> Vec<RankedMatch<'a>> {
        let mut hits: Vec<RankedMatch<'a>> = Vec::new();
        let mut doc_index = 0;
        for section in corpus.sections() {
            let section_matches = topic.is_none_or(|topic| section.slug_matches(topic));
            for guideline in &section.guidelines {
                let order = doc_index;
                let entry = self.entries.get(doc_index);
                doc_index += 1;
                if !section_matches {
                    continue;
                }
                let Some(entry) = entry else {
                    continue;
                };
                let score: f64 = query
                    .terms
                    .iter()
                    .map(|term| entry.score(term) * self.idf(term))
                    .sum();
                let exact_id = query.exact_ids.contains(&guideline.id);
                if exact_id || score > 0.0 {
                    hits.push(RankedMatch {
                        index: order,
                        guideline,
                        score,
                        exact_id,
                    });
                }
            }
        }
        hits.sort_by(|left, right| {
            right
                .exact_id
                .cmp(&left.exact_id)
                .then_with(|| right.score.total_cmp(&left.score))
                .then_with(|| left.index.cmp(&right.index))
        });
        hits.truncate(limit);
        hits
    }

    /// Return the Match Provenance for one ranked hit of `query`.
    fn provenance(
        &self,
        ranked: &RankedMatch<'_>,
        query: &Query,
        words: &[String],
    ) -> Option<MatchProvenance> {
        self.entries
            .get(ranked.index)?
            .provenance(&ranked.guideline.id, words, query)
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

    /// Return why this indexed guideline matched `query`, or `None` when no
    /// word does.
    fn provenance(
        &self,
        guideline_id: &GuidelineId,
        words: &[String],
        query: &Query,
    ) -> Option<MatchProvenance> {
        let exact_id = query.exact_ids.contains(guideline_id);
        let mut matched: Vec<String> = Vec::new();
        for raw in words {
            let id_word = trim_id_punctuation(raw);
            if exact_id
                && is_exact_id_candidate(id_word, query.single_word)
                && GuidelineId::parse(id_word).as_ref() == Some(guideline_id)
            {
                let lower = id_word.to_lowercase();
                if !matched.contains(&lower) {
                    matched.push(lower);
                }
                continue;
            }
            for token in raw_tokens(raw) {
                if self.contains(&stem(&token)) && !matched.contains(&token) {
                    matched.push(token);
                }
            }
        }
        (!matched.is_empty()).then_some(MatchProvenance {
            exact_id,
            words: matched,
        })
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
fn query_terms<'a>(words: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut terms = Vec::new();
    for word in words {
        for term in tokenize(word) {
            if seen.insert(term.clone()) {
                terms.push(term);
            }
        }
    }
    terms
}

/// Trim non-id punctuation from both ends of a query word.
fn trim_id_punctuation(word: &str) -> &str {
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
