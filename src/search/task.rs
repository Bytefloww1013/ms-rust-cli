//! Task Match policy over free-form task text.
//!
//! Owns the task vocabulary, word-boundary trimming, phrase expansion, score
//! floors, and the two-pass exact-id plus leftover search over [`SearchIndex`],
//! returning matched guidelines with Match Provenance.

use std::collections::HashSet;

use super::{
    IndexedGuideline, Query, RankedMatch, SearchIndex, index_for, is_exact_id_candidate,
    raw_tokens, stem,
};
use crate::corpus::{Corpus, Guideline, GuidelineId};

/// Maximum number of hits that each task search routes to guidelines.
const TASK_HITS: usize = 5;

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

/// Generic task verbs and filler ignored only when routing task text.
///
/// Kept separate from `search::STOP_WORDS` so explicit `msrust search`
/// queries keep their existing ranking and acceptance tests.
///
/// Listing `new`, `function` and `task` keeps `"add a new subcommand"`,
/// `"refactor this function"`, `"finish the task"` and `"run the task"` quiet.
/// Some guidelines have one of these words as their key word. Entries in
/// [`TASK_PHRASES`] bring them back for the wording of each entry:
/// `M-LATEST-EDITION` for `"create a new crate"`, `M-YIELD-POINTS` for
/// `"spawn a task on tokio"` and `M-REGULAR-FN` for `"should this be a method
/// or a function"`. Other wordings, such as `"should this be a function or a
/// method"`, still lose them. `tasks` stays unlisted, so `"spawn tasks on
/// tokio"` and other async work still reach `M-YIELD-POINTS`.
const TASK_STOP_WORDS: &[&str] = &[
    "about",
    "add",
    "added",
    "adding",
    "adds",
    "all",
    "allow",
    "allows",
    "also",
    "any",
    "around",
    "avoid",
    "avoided",
    "avoiding",
    "avoids",
    "better",
    "bug",
    "bugs",
    "change",
    "changed",
    "changes",
    "changing",
    "check",
    "checked",
    "checking",
    "checks",
    "clean",
    "cleaned",
    "cleaning",
    "cleans",
    "cleanup",
    "code",
    "create",
    "created",
    "creates",
    "creating",
    "current",
    "delete",
    "deleted",
    "deletes",
    "deleting",
    "ensure",
    "ensures",
    "existing",
    "file",
    "files",
    "fix",
    "fixed",
    "fixes",
    "fixing",
    "fn",
    "function",
    "functions",
    "get",
    "gets",
    "getting",
    "good",
    "handle",
    "handled",
    "handles",
    "handling",
    "implement",
    "implemented",
    "implementing",
    "implements",
    "improve",
    "improved",
    "improves",
    "improving",
    "issue",
    "issues",
    "just",
    "keep",
    "keeping",
    "keeps",
    "logic",
    "made",
    "make",
    "makes",
    "making",
    "manage",
    "managed",
    "manages",
    "managing",
    "more",
    "move",
    "moved",
    "moves",
    "moving",
    "need",
    "needed",
    "needs",
    "new",
    "old",
    "only",
    "out",
    "over",
    "part",
    "project",
    "refactor",
    "refactored",
    "refactoring",
    "refactors",
    "remove",
    "removed",
    "removes",
    "removing",
    "rename",
    "renamed",
    "renames",
    "renaming",
    "replace",
    "replaced",
    "replaces",
    "replacing",
    "repo",
    "repository",
    "run",
    "running",
    "runs",
    "set",
    "sets",
    "setting",
    "simple",
    "small",
    "some",
    "support",
    "supported",
    "supporting",
    "supports",
    "task",
    "thing",
    "things",
    "up",
    "update",
    "updated",
    "updates",
    "updating",
    "use",
    "used",
    "uses",
    "using",
    "via",
    "way",
    "work",
    "worked",
    "working",
    "works",
    "write",
    "writes",
    "writing",
    "written",
    "wrote",
];

/// A task phrase and the corpus terms that it means.
struct TaskPhrase {
    /// Lowercase words separated by single spaces, matched in order as whole
    /// words of the task.
    phrase: &'static str,
    /// Words that the task's scored terms gain when the phrase matches.
    terms: &'static [&'static str],
}

/// Plain task phrases for guidelines that use a Rust term instead.
///
/// Task text reaches a guideline only through words that both share. When a
/// task contains a phrase, its terms join the scored task terms, and
/// [`SearchIndex`] scores them with the other task words, so no entry
/// names a guideline id. Phrases match the raw task, before [`TASK_STOP_WORDS`]
/// drops any word, so an entry may hold a stop word. Phrase terms are scored
/// only; they never act as exact guideline ids, so a leftover word that is a
/// phrase term does not pin a guideline by exact id.
///
/// A term that matches a guideline id or title scores that guideline high:
/// `send` alone scores `M-TYPES-SEND` at 56.35, and `msrv` scores `M-MSRV` at
/// 79.54. The floor from [`TASK_SCORE_RATIO`] rises with that score, so the
/// target usually becomes the only hit. Add an entry only when its guideline
/// is the right answer for nearly every task that contains the phrase, and
/// route a few such tasks with `msrust route --task` before you add it.
///
/// Phrases match whole words without stemming. Plural forms such as
/// `minimum supported rust versions` are left out on purpose, to keep the
/// table small. Other wordings of an entry, such as `spawn the task` or
/// `function or a method`, are left out for the same reason.
///
/// - `thread safe`, `thread safety` and `threadsafe`: Rust marks thread-safe
///   types with `Send`, and `M-TYPES-SEND` ("Types are Send") contains none
///   of these phrases. `sync` is left out: `M-TYPES-SEND` lacks it, and the
///   corpus uses it only in code, in `unsafe impl Sync` in `M-UNSOUND` and in
///   `std::sync` imports in `M-AVOID-STATICS` and `M-DI-HIERARCHY`.
/// - `minimum supported rust version` and `minimum rust version`: the body of
///   `M-MSRV` defines `MSRV` as the first phrase, but the words of either
///   phrase alone score `M-MACRO-VERSION-PIN` and `M-CRATES-IN-WORKSPACE`
///   above it. `supported` is a stop word, so the first phrase matches only on
///   the raw task.
/// - `create a new crate`: `create` and `new` are stop words, so `crate`
///   alone matches the crate layout guidelines and not `M-LATEST-EDITION`
///   ("New crates target latest edition"). The term `edition` comes from its
///   title. The phrase holds the verb because `new crate` alone would also
///   match a dependency task such as `"pull in a new crate for logging"`,
///   where the high score of `edition` would drop `M-LOG-NOT-PRINT` below the
///   floor. Tasks without the verb, such as `"start a new crate"` and `"add a
///   new crate to the workspace"`, route as if the entry did not exist. A
///   compound such as `crate-level` or `crate_type` still matches, so
///   `"create a new crate-level doc comment"` selects only this guideline.
/// - `spawn a task`: `task` is a stop word, and `M-YIELD-POINTS` ("Long-running
///   tasks should have yield points") shares no other word with `"spawn a task
///   on tokio"`. The term `task` puts the stop word back for this phrase only.
///   It scores high, so `M-ASYNC-STACK-SIZE` and `M-TYPES-SEND` can drop below
///   the floor for tasks such as `"spawn a task on the runtime"`.
/// - `method or a function`: `function` is a stop word. The term `regular`
///   comes from the title of `M-REGULAR-FN` ("Prefer regular over associated
///   functions"). The term `function` would also select `M-ASYNC-FN` and
///   `M-ASYNC-STACK-SIZE`.
const TASK_PHRASES: &[TaskPhrase] = &[
    TaskPhrase {
        phrase: "thread safe",
        terms: &["send"],
    },
    TaskPhrase {
        phrase: "thread safety",
        terms: &["send"],
    },
    TaskPhrase {
        phrase: "threadsafe",
        terms: &["send"],
    },
    TaskPhrase {
        phrase: "minimum supported rust version",
        terms: &["msrv"],
    },
    TaskPhrase {
        phrase: "minimum rust version",
        terms: &["msrv"],
    },
    TaskPhrase {
        phrase: "create a new crate",
        terms: &["edition"],
    },
    TaskPhrase {
        phrase: "spawn a task",
        terms: &["task"],
    },
    TaskPhrase {
        phrase: "method or a function",
        terms: &["regular"],
    },
];

/// Match free-form `task` text to guidelines in `corpus`.
///
/// A guideline id that the task names is always kept. The top score is taken
/// over every hit, named ones included, so a named id never lowers the
/// floor for the other hits. When the task names an id, a second search scores
/// the other task words on their own, with a floor from
/// [`TASK_LEFTOVER_SCORE_RATIO`], so the high score of the named id does not
/// hide what those words match. The second search adds only guidelines that
/// are not selected yet.
///
/// The terms of each [`TASK_PHRASES`] entry that the task contains join the
/// scored terms before both searches. The second search therefore scores them
/// with the other words outside the named ids, so `"follow
/// M-LINT-OVERRIDE-EXPECT and keep it thread safe"` still reaches
/// `M-TYPES-SEND`, which scores below the floor that the named id sets. A
/// Match Provenance can show such a term, such as `send`, although the task
/// does not contain it.
#[must_use]
pub(crate) fn task_matches<'a>(corpus: &'a Corpus, task: &str) -> Vec<TaskMatch<'a>> {
    let base_words = filter_task_text(corpus, task);
    let mut words = base_words.clone();
    append_phrase_terms(task, &mut words);
    if words.is_empty() {
        return Vec::new();
    }
    let query = Query::from_words(
        base_words.iter().map(String::as_str),
        words.iter().map(String::as_str),
    );
    let index = index_for(corpus);
    let mut matches = Vec::new();
    add_task_pass(
        index.as_ref(),
        corpus,
        &query,
        &words,
        TASK_SCORE_RATIO,
        Some(&query.exact_ids),
        &mut matches,
    );
    let Some(leftover) = leftover_words(corpus, &words, &query.exact_ids) else {
        return matches;
    };
    let leftover_query = Query::from_words(
        std::iter::empty::<&str>(),
        leftover.iter().map(String::as_str),
    );
    let mut leftover_matches = Vec::new();
    add_task_pass(
        index.as_ref(),
        corpus,
        &leftover_query,
        &leftover,
        TASK_LEFTOVER_SCORE_RATIO,
        None,
        &mut leftover_matches,
    );
    let mut selected: HashSet<GuidelineId> = matches
        .iter()
        .map(|matched| matched.guideline.id.clone())
        .collect();
    for matched in leftover_matches {
        if selected.insert(matched.guideline.id.clone()) {
            matches.push(matched);
        }
    }
    matches
}

/// Append matches that clear the score floor for one structured task query.
///
/// The floor is `ratio` times the top score, and at least [`TASK_MIN_SCORE`].
/// The top score is the highest score of all hits, exempt ones included. The
/// result keeps a hit whose id is in `exempt` even when it scores below the
/// floor, and leaves out a hit with no Match Provenance.
fn add_task_pass<'a>(
    index: &SearchIndex,
    corpus: &'a Corpus,
    query: &Query,
    words: &[String],
    ratio: f64,
    exempt: Option<&HashSet<GuidelineId>>,
    matches: &mut Vec<TaskMatch<'a>>,
) {
    let ranked = index.rank(corpus, query, None, TASK_HITS);
    let top_score = ranked.iter().map(|hit| hit.score).reduce(f64::max);
    let floor = top_score.map_or(TASK_MIN_SCORE, |top| TASK_MIN_SCORE.max(top * ratio));
    for hit in ranked {
        let is_exempt = exempt.is_some_and(|ids| ids.contains(&hit.guideline.id));
        if !is_exempt && hit.score < floor {
            continue;
        }
        let Some(provenance) = provenance(index, &hit, query, words) else {
            continue;
        };
        matches.push(TaskMatch {
            guideline: hit.guideline,
            provenance,
        });
    }
}

/// Return the Match Provenance for one ranked hit of `query`.
fn provenance(
    index: &SearchIndex,
    ranked: &RankedMatch<'_>,
    query: &Query,
    words: &[String],
) -> Option<MatchProvenance> {
    let entry = index.entries.get(ranked.index)?;
    provenance_for_guideline(entry, &ranked.guideline.id, words, query)
}

/// Return why `entry` matched `query`, or `None` when no word does.
fn provenance_for_guideline(
    entry: &IndexedGuideline,
    guideline_id: &GuidelineId,
    words: &[String],
    query: &Query,
) -> Option<MatchProvenance> {
    let exact_id = query.exact_ids.contains(guideline_id);
    let mut matched: Vec<String> = Vec::new();
    for raw in words {
        let id_word = trim_word_boundary(raw);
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
            if entry.contains(&stem(&token)) && !matched.contains(&token) {
                matched.push(token);
            }
        }
    }
    (!matched.is_empty()).then_some(MatchProvenance {
        exact_id,
        words: matched,
    })
}

/// Return the task words that do not name a guideline in `named`.
///
/// Returns `None` when every word names one, and when no word does, because
/// then the result would equal `words`. A word names a guideline only when
/// [`Corpus::guideline`] resolves it, so `thread-safe` stays in the result even
/// when `named` holds `M-THREAD-SAFE`, an id that the corpus lacks. A bare
/// word that resolves to a named id also leaves the result, so
/// `"M-UNSAFE unsafe performance"` searches only `performance`. Words use
/// [`trim_word_boundary`], the same rule as exact id matching, so both see the
/// same word boundaries.
fn leftover_words(
    corpus: &Corpus,
    words: &[String],
    named: &HashSet<GuidelineId>,
) -> Option<Vec<String>> {
    let leftover: Vec<String> = words
        .iter()
        .filter(|word| {
            corpus
                .guideline(trim_word_boundary(word))
                .is_none_or(|guideline| !named.contains(&guideline.id))
        })
        .cloned()
        .collect();
    (!leftover.is_empty() && leftover.len() < words.len()).then_some(leftover)
}

/// Trim characters other than Unicode alphanumerics and `-` from both ends of
/// `raw`.
///
/// Keeps Unicode alphanumeric characters (`char::is_alphanumeric`) and `-` at
/// both ends and trims everything else, including ASCII punctuation,
/// underscores, and whitespace. Task filtering, exact id candidates, Match
/// Provenance, and leftover words all use this single word-boundary rule.
pub(super) fn trim_word_boundary(raw: &str) -> &str {
    raw.trim_matches(|ch: char| !(ch.is_alphanumeric() || ch == '-'))
}

/// Filter generic task verbs and filler from `task` into retained words.
///
/// A word that names a guideline id, such as `M-UNSAFE,` or
/// `static-verification`, reaches scoring whole. Any other word is split at
/// every non-alphanumeric character, as search tokenizes it, and each piece
/// that [`TASK_STOP_WORDS`] lists is dropped, so `bug-fix` and `add/fix` drop
/// entirely and `error-handling` keeps only `error`. A word that loses no piece
/// is kept unchanged. Pieces are compared as written, not by stem, so
/// `settings` and `tasks` stay in the words.
fn filter_task_text(corpus: &Corpus, task: &str) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for raw in task.split_whitespace() {
        let word = trim_word_boundary(raw);
        if word.is_empty() {
            continue;
        }
        if corpus.guideline(word).is_some() {
            kept.push(raw.to_owned());
            continue;
        }
        let lowered = word.to_lowercase();
        let pieces: Vec<&str> = lowered
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|piece| !piece.is_empty())
            .collect();
        let survivors: Vec<&str> = pieces
            .iter()
            .copied()
            .filter(|piece| !TASK_STOP_WORDS.contains(piece))
            .collect();
        if survivors.len() == pieces.len() {
            kept.push(raw.to_owned());
        } else {
            kept.extend(survivors.into_iter().map(str::to_owned));
        }
    }
    kept
}

/// Append the terms of each [`TASK_PHRASES`] entry that `task` contains.
///
/// A phrase matches when its words occur in order as whole words inside one
/// clause of `task`. Case is ignored. Clauses end at every character that
/// [`stays_in_clause`] rejects, such as `,`, `.`, `(`, a spaced dash and the
/// line break before a blank line, so neither `thread, safe` nor
/// `thread - safe` matches `thread safe`. Inside a clause, words split at
/// every non-alphanumeric character, so `Thread-Safe` matches the phrase
/// `thread safe`, and the text `thread safety` does not. Leaves `words`
/// unchanged when no phrase matches.
fn append_phrase_terms(task: &str, words: &mut Vec<String>) {
    let lowered: Vec<char> = task.to_lowercase().chars().collect();
    let marked: String = lowered
        .iter()
        .enumerate()
        .map(|(index, &ch)| {
            if stays_in_clause(&lowered, index) {
                ch
            } else {
                '.'
            }
        })
        .collect();
    let clauses: Vec<Vec<&str>> = marked
        .split('.')
        .map(|clause| {
            clause
                .split(|ch: char| !ch.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .collect()
        })
        .collect();
    for entry in TASK_PHRASES {
        let phrase: Vec<&str> = entry.phrase.split(' ').collect();
        let found = clauses
            .iter()
            .any(|clause| clause.windows(phrase.len()).any(|window| window == phrase));
        if !found {
            continue;
        }
        for term in entry.terms {
            words.push((*term).to_owned());
        }
    }
}

/// Return `true` when the character at `index` of `chars` can sit inside one
/// clause of task text.
///
/// Letters, digits, `_` and whitespace join words, so a tab, an NBSP and a
/// single line break do too. A line break that starts a line holding only
/// whitespace ends the clause. The hyphens `-`, U+2010 and U+2011 and the en
/// dash U+2013 join words only with a letter or digit on both sides, so
/// `thread-safe` stays one clause and `thread - safe` does not. A hyphen
/// before a line break, as in `thread-\nsafe`, and a double hyphen, as in
/// `thread--safe`, end the clause too. Every other character, such as `,`,
/// `.`, `;` or a bracket, ends the clause.
fn stays_in_clause(chars: &[char], index: usize) -> bool {
    let ch = chars[index];
    let after = &chars[index + 1..];
    match ch {
        '\n' => !after
            .iter()
            .take_while(|next| next.is_whitespace())
            .any(|&next| next == '\n'),
        '-' | '\u{2010}' | '\u{2011}' | '\u{2013}' => {
            index
                .checked_sub(1)
                .is_some_and(|before| chars[before].is_alphanumeric())
                && after.first().is_some_and(|next| next.is_alphanumeric())
        }
        _ => ch.is_alphanumeric() || ch.is_whitespace() || ch == '_',
    }
}

#[cfg(test)]
mod tests {
    use super::{
        TASK_PHRASES, append_phrase_terms, filter_task_text, leftover_words, task_matches,
        trim_word_boundary,
    };
    use crate::corpus::corpus;
    use crate::search::{SearchOptions, search};

    fn words_with_phrases(task: &str, base: &[&str]) -> Vec<String> {
        let mut words: Vec<String> = base.iter().map(|word| (*word).to_owned()).collect();
        append_phrase_terms(task, &mut words);
        words
    }

    #[test]
    fn every_task_phrase_term_exists_in_the_corpus() {
        let corpus = corpus();
        let options = SearchOptions {
            limit: 1,
            topic: None,
        };
        for entry in TASK_PHRASES {
            let phrase = entry.phrase;
            assert!(
                phrase.split(' ').all(|word| {
                    !word.is_empty()
                        && word
                            .chars()
                            .all(|ch| ch.is_alphanumeric() && !ch.is_uppercase())
                }),
                "phrase {phrase:?} is not lowercase words separated by single spaces"
            );
            assert!(!entry.terms.is_empty(), "phrase {phrase:?} has no terms");
            for term in entry.terms {
                let hits = search(corpus, term, &options);
                assert!(
                    hits.first().is_some_and(|hit| hit.score > 0.0),
                    "missing corpus term {term:?} for phrase {phrase:?}"
                );
            }
        }
    }

    #[test]
    fn phrases_match_whole_words_inside_one_clause() {
        assert_eq!(
            words_with_phrases("make it Thread-Safe!", &["make"]),
            ["make", "send"]
        );
        for (task, terms) in [
            ("thread safe", "send"),
            ("(thread safe)", "send"),
            (".thread safe.", "send"),
            ("thread_safe", "send"),
            ("thread-safe", "send"),
            ("thread\tsafe", "send"),
            ("thread\nsafe", "send"),
            ("thread\r\nsafe", "send"),
            ("thread\u{a0}safe", "send"),
            ("thread\t\nsafe", "send"),
            ("thread\u{2010}safe", "send"),
            ("thread\u{2011}safe", "send"),
            ("thread\u{2013}safe", "send"),
            ("d\u{e9}j\u{e0} THREAD SAFETY", "send"),
            ("make this threadsafe", "send"),
            ("raise the minimum rust version", "msrv"),
        ] {
            assert_eq!(words_with_phrases(task, &[]), [terms], "task: {task:?}");
        }
        for task in [
            "threads safe",
            "thread safely",
            "thread safeness",
            "safe thread",
            "thread, safe",
            "thread. Safety first",
            "thread - safe",
            "thread -safe",
            "thread- safe",
            "thread-\nsafe",
            "thread--safe",
            "thread \u{2013} safe",
            "thread\n- safe",
            "thread\n\nsafe",
            "thread\n \t\nsafe",
            "thread\r\n\r\nsafe",
            "minimum supported rust versions",
        ] {
            assert_eq!(
                words_with_phrases(task, &["query"]),
                ["query"],
                "task: {task:?}"
            );
        }
    }

    #[test]
    fn trim_word_boundary_keeps_unicode_alphanumerics_and_hyphens() {
        assert_eq!(trim_word_boundary("(M-UNSAFE,;"), "M-UNSAFE");
        assert_eq!(trim_word_boundary("__M-UNSAFE__"), "M-UNSAFE");
        assert_eq!(trim_word_boundary("-M-UNSAFE-"), "-M-UNSAFE-");
        assert_eq!(
            trim_word_boundary("\u{e9}M-STATIC-VERIFICATION"),
            "\u{e9}M-STATIC-VERIFICATION"
        );
        assert_eq!(trim_word_boundary("M-UNSAFE\u{e9}"), "M-UNSAFE\u{e9}");
        assert_eq!(
            trim_word_boundary("\u{661}M-UNSAFE\u{661}"),
            "\u{661}M-UNSAFE\u{661}"
        );
        assert_eq!(trim_word_boundary("\u{2014}M-UNSAFE\u{2013}"), "M-UNSAFE");
        assert_eq!(trim_word_boundary("!@#"), "");
    }

    #[test]
    fn task_filter_drops_stop_words_and_keeps_guideline_ids() {
        assert_eq!(
            filter_task_text(
                corpus(),
                "fix M-UNSAFE, add/fix code clean-up error-handling tasks"
            ),
            ["M-UNSAFE,", "error", "tasks"]
        );
    }

    #[test]
    fn task_unicode_letter_keeps_a_word_from_naming_an_exact_id() {
        assert_eq!(
            filter_task_text(corpus(), "\u{e9}M-STATIC-VERIFICATION"),
            ["\u{e9}M-STATIC-VERIFICATION"]
        );
        let static_verification = task_matches(corpus(), "\u{e9}M-STATIC-VERIFICATION");
        let matched = static_verification
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-STATIC-VERIFICATION")
            .expect("M-STATIC-VERIFICATION matches its tokens");
        assert!(!matched.provenance.exact_id);
        assert_eq!(matched.provenance.words, ["static", "verification"]);

        let matches = task_matches(corpus(), "\u{e9}M-UNSAFE");
        let unsafe_match = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-UNSAFE")
            .expect("M-UNSAFE matches the unsafe token");
        assert!(!unsafe_match.provenance.exact_id);
        assert_eq!(unsafe_match.provenance.words, ["unsafe"]);
    }

    #[test]
    fn task_matches_report_exact_id_and_token_provenance() {
        let matches = task_matches(corpus(), "fix M-UNSAFE,");
        let exact = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-UNSAFE")
            .expect("M-UNSAFE matches");
        assert!(exact.provenance.exact_id);
        assert_eq!(exact.provenance.words, ["m-unsafe"]);

        let token = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-UNSAFE-IMPLIES-UB")
            .expect("M-UNSAFE-IMPLIES-UB matches");
        assert!(!token.provenance.exact_id);
        assert_eq!(token.provenance.words, ["unsafe"]);
    }

    #[test]
    fn task_matches_report_stemmed_words_and_drop_stop_words() {
        let matches = task_matches(corpus(), "add logging to the http client");
        let structured = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-LOG-STRUCTURED")
            .expect("M-LOG-STRUCTURED matches");
        assert!(!structured.provenance.exact_id);
        assert_eq!(structured.provenance.words, ["logging", "http"]);

        let overhead = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-LOG-OVERHEAD")
            .expect("M-LOG-OVERHEAD matches");
        assert_eq!(overhead.provenance.words, ["logging"]);

        assert!(task_matches(corpus(), "add a CLI flag").is_empty());
    }

    #[test]
    fn task_matches_keep_named_ids_below_the_floor() {
        let matches = task_matches(corpus(), "write integration tests per M-OOBE");
        let named = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-OOBE")
            .expect("M-OOBE is kept");
        assert!(named.provenance.exact_id);
        assert_eq!(named.provenance.words, ["m-oobe"]);
    }

    #[test]
    fn task_matches_drop_weak_leftover_words_below_the_second_floor() {
        let matches = task_matches(corpus(), "set target-cpu for release builds");
        let ids: Vec<&str> = matches
            .iter()
            .map(|matched| matched.guideline.id.as_str())
            .collect();
        assert!(ids.contains(&"M-TARGET-CPU"), "matches: {ids:?}");
        for weak in ["M-SHRINK-TO-FIT", "M-LATEST-EDITION"] {
            assert!(!ids.contains(&weak), "matches: {ids:?}");
        }
    }

    #[test]
    fn task_matches_keep_one_floor_for_a_hyphenated_word_that_names_no_id() {
        let matches = task_matches(corpus(), "proc-macro errors");
        let mut ids: Vec<&str> = matches
            .iter()
            .map(|matched| matched.guideline.id.as_str())
            .collect();
        ids.sort_unstable();
        assert_eq!(
            ids,
            [
                "M-EXAMPLE-OVER-PROC",
                "M-MACRO-MAIN-CRATE",
                "M-MACRO-VERSION-PIN",
                "M-PROC-IMPL",
                "M-PROC-IMPLIED-ITEMS",
            ]
        );
    }

    #[test]
    fn leftover_words_exclude_named_ids_and_single_leftovers_stay_unpinned() {
        let matches = task_matches(corpus(), "M-LINT-OVERRIDE-EXPECT msrv");
        let msrv = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-MSRV")
            .expect("M-MSRV matches the leftover word");
        assert!(!msrv.provenance.exact_id);
        assert_eq!(msrv.provenance.words, ["msrv"]);

        let named = crate::corpus::GuidelineId::parse("M-LINT-OVERRIDE-EXPECT")
            .into_iter()
            .collect();
        assert_eq!(
            leftover_words(
                corpus(),
                &["M-LINT-OVERRIDE-EXPECT".to_owned(), "msrv".to_owned()],
                &named
            ),
            Some(vec!["msrv".to_owned()])
        );
    }

    #[test]
    fn task_matches_expand_phrase_terms_for_scoring_and_provenance() {
        // M-LINT-OVERRIDE-EXPECT scores 177.0, so the first floor of 70.8
        // drops M-TYPES-SEND at 59.35. Only the leftover search selects it.
        let matches = task_matches(
            corpus(),
            "follow M-LINT-OVERRIDE-EXPECT and keep it thread safe",
        );
        let named = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-LINT-OVERRIDE-EXPECT")
            .expect("named id matches");
        assert!(named.provenance.exact_id);
        let send = matches
            .iter()
            .find(|matched| matched.guideline.id.as_str() == "M-TYPES-SEND")
            .expect("phrase term reaches M-TYPES-SEND");
        assert!(!send.provenance.exact_id);
        assert!(send.provenance.words.iter().any(|word| word == "send"));
    }
}
