//! Evidence-based routing from task text, source files, and repositories.

mod rules;
mod scan;
mod signals;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::corpus::{Corpus, GuidelineId};
use crate::error::CliError;
use crate::search::{SearchOptions, exact_id_matches, matched_query_words, search, trim_id_word};

use rules::{RULES, Signal, Target};

pub(crate) use scan::MAX_RS_FILES;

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

/// Generic task verbs and filler ignored only when routing task text.
///
/// Kept separate from `search::STOP_WORDS` so explicit `msrust search` queries
/// keep their existing ranking and acceptance tests.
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
    /// Words that the task query gains when the phrase matches.
    terms: &'static [&'static str],
}

/// Plain task phrases for guidelines that use a Rust term instead.
///
/// Task text reaches a guideline only through words that both share. When a
/// task contains a phrase, its terms join the query, and [`search`] scores them
/// with the other task words, so no entry names a guideline id. Phrases match
/// the raw task, before [`TASK_STOP_WORDS`] drops any word, so an entry may
/// hold a stop word.
///
/// A term that matches a guideline id or title scores that guideline high:
/// `send` alone scores `M-TYPES-SEND` at 56.35, and `msrv` scores `M-MSRV` at
/// 79.54. The floor from [`TASK_SCORE_RATIO`] rises with that score, so the
/// target usually becomes the only hit. Add an entry only when its guideline
/// is the right answer for nearly every task that contains the phrase, and
/// route a few such tasks with `msrust route --task` before you add it.
///
/// Give each phrase a word that [`TASK_STOP_WORDS`] does not list. That word
/// stays in the query, so the query never shrinks to a lone term, which
/// [`exact_id_matches`] would read as a guideline id.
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

/// Inputs for one routing request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteRequest {
    /// Task text matched through ranked search.
    pub task: Option<String>,
    /// Files whose Rust source or `Cargo.toml` text is scanned.
    pub files: Vec<PathBuf>,
    /// Repository directory scanned for `Cargo.toml` and `.rs` files.
    pub repo: Option<PathBuf>,
    /// Whether section rules expand into individual guideline entries.
    pub expand: bool,
}

impl RouteRequest {
    /// Create a request from task text, files, and a repository directory.
    #[must_use]
    pub fn new(task: Option<String>, files: Vec<PathBuf>, repo: Option<PathBuf>) -> Self {
        Self {
            task,
            files,
            repo,
            expand: false,
        }
    }
}

/// One guideline entry returned by routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEntry {
    /// Normalized guideline id, such as `M-UNSAFE`.
    pub id: String,
    /// Guideline title from the heading.
    pub title: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
    /// Slug of the section that contains the guideline.
    pub section: String,
    /// Every reason the guideline was selected; empty for baseline entries.
    pub reasons: Vec<String>,
    /// Whether the entry is a universal baseline guideline.
    pub baseline: bool,
}

/// One section entry selected by a section-level routing rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteTopic {
    /// Lowercase hyphen-separated section slug.
    pub slug: String,
    /// Section title from the guidelines text.
    pub title: String,
    /// Number of guidelines in the section.
    pub count: usize,
    /// Every reason the section was selected.
    pub reasons: Vec<String>,
}

/// Ordered route entries, selected topics, and scan status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteResult {
    /// Selected entries first, then baseline entries in upstream order.
    pub entries: Vec<RouteEntry>,
    /// Selected topics ordered by reason count, then upstream section order.
    pub topics: Vec<RouteTopic>,
    /// Whether the repository scan hit the `.rs` file limit.
    pub truncated_rs_files: bool,
    /// One-line warnings for unreadable, non-UTF-8, or unparseable inputs.
    pub warnings: Vec<String>,
}

/// Route a task, files, and a repository to ordered guidelines and topics.
///
/// Selected guideline entries sort by reason count, highest first, then
/// upstream guideline order. By default, rules targeting whole sections produce
/// `topics` entries sorted by reason count, highest first, then upstream
/// section order; when `request.expand` is `true`, section rules expand into
/// `entries` instead and `topics` is empty. Universal guidelines follow as
/// baseline entries marked `baseline: true`.
///
/// # Errors
///
/// Returns a file error when a requested file cannot be read or when the
/// repository path is missing, not a directory, or cannot be scanned.
///
/// # Examples
///
/// ```
/// use ms_rust_cli::corpus::corpus;
/// use ms_rust_cli::route::{RouteRequest, route};
///
/// let request = RouteRequest::new(Some("unsafe".to_owned()), Vec::new(), None);
/// let result = route(corpus(), &request).expect("task routing succeeds");
/// assert!(!result.entries.is_empty());
/// ```
pub fn route(corpus: &Corpus, request: &RouteRequest) -> Result<RouteResult, CliError> {
    let mut guideline_reasons: HashMap<String, Vec<String>> = HashMap::new();
    let mut topic_reasons: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(task) = &request.task {
        add_task_reasons(corpus, task, &mut guideline_reasons);
    }

    let scanned = scan::scan(&request.files, request.repo.as_deref())?;

    apply_signals(
        corpus,
        &scanned.signals,
        request.expand,
        &mut guideline_reasons,
        &mut topic_reasons,
    );
    let entries = build_entries(corpus, &guideline_reasons);
    let topics = build_topics(corpus, &topic_reasons);
    Ok(RouteResult {
        entries,
        topics,
        truncated_rs_files: scanned.truncated_rs_files,
        warnings: scanned.warnings,
    })
}

/// Add reasons for ranked task search hits that clear the relevance floor.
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
/// query before both searches. The second search therefore scores them with
/// the other words outside the named ids, so `"follow M-LINT-OVERRIDE-EXPECT
/// and keep it thread safe"` still reaches `M-TYPES-SEND`, which scores below
/// the floor that the named id sets. A reason can show such a term, such as
/// `send`, although the task does not contain it.
fn add_task_reasons(corpus: &Corpus, task: &str, reasons: &mut HashMap<String, Vec<String>>) {
    let query = add_phrase_terms(task, filter_task_text(corpus, task));
    if query.is_empty() {
        return;
    }
    let named = exact_id_matches(&query);
    for (id, reason) in task_hit_reasons(corpus, &query, TASK_SCORE_RATIO, &named) {
        add_reason(reasons, id.as_str(), &reason);
    }
    let Some(leftover) = words_outside_named_ids(corpus, &query, &named) else {
        return;
    };
    let leftover_hits = task_hit_reasons(
        corpus,
        &leftover,
        TASK_LEFTOVER_SCORE_RATIO,
        &HashSet::new(),
    );
    for (id, reason) in leftover_hits {
        if !reasons.contains_key(id.as_str()) {
            add_reason(reasons, id.as_str(), &reason);
        }
    }
}

/// Return the reason for each search hit of `query` that clears its floor.
///
/// The floor is `ratio` times the top score, and at least [`TASK_MIN_SCORE`].
/// The top score is the highest score of all hits, exempt ones included. The
/// result keeps a hit whose id is in `exempt` even when it scores below the
/// floor, and leaves out a hit that matches no query word.
fn task_hit_reasons<'a>(
    corpus: &'a Corpus,
    query: &str,
    ratio: f64,
    exempt: &HashSet<GuidelineId>,
) -> Vec<(&'a GuidelineId, String)> {
    let options = SearchOptions {
        limit: TASK_HITS,
        topic: None,
    };
    let hits = search(corpus, query, &options);
    let top_score = hits.iter().map(|hit| hit.score).reduce(f64::max);
    let floor = top_score.map_or(TASK_MIN_SCORE, |top| TASK_MIN_SCORE.max(top * ratio));
    hits.into_iter()
        .filter(|hit| exempt.contains(&hit.guideline.id) || hit.score >= floor)
        .filter_map(|hit| {
            let words = matched_query_words(query, hit.guideline);
            (!words.is_empty()).then(|| {
                let reason = format!("task text matches: {}", words.join(" "));
                (&hit.guideline.id, reason)
            })
        })
        .collect()
}

/// Return the words of `query` that do not name a guideline in `named`.
///
/// Returns `None` when every word names one, and when no word does, because
/// then the result would equal `query`. A word names a guideline only when
/// [`Corpus::guideline`] resolves it, so `thread-safe` stays in the result even
/// when `named` holds `M-THREAD-SAFE`, an id that the corpus lacks. A bare
/// word that resolves to a named id also leaves the result, so
/// `"M-UNSAFE unsafe performance"` searches only `performance`. Words are
/// trimmed as [`exact_id_matches`] trims them, so both see the same word
/// boundaries.
fn words_outside_named_ids(
    corpus: &Corpus,
    query: &str,
    named: &HashSet<GuidelineId>,
) -> Option<String> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let leftover: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| {
            corpus
                .guideline(trim_id_word(word))
                .is_none_or(|guideline| !named.contains(&guideline.id))
        })
        .collect();
    (!leftover.is_empty() && leftover.len() < words.len()).then(|| leftover.join(" "))
}

/// Trim characters other than alphanumerics and `-` from both ends of `raw`.
fn trim_task_word(raw: &str) -> &str {
    raw.trim_matches(|ch: char| !(ch.is_alphanumeric() || ch == '-'))
}

/// Drop generic task verbs and filler from `task` before search.
///
/// A word that names a guideline id, such as `M-UNSAFE,` or
/// `static-verification`, reaches [`search`] whole. Any other word is split at
/// every non-alphanumeric character, as [`search`] tokenizes it, and each piece
/// that [`TASK_STOP_WORDS`] lists is dropped, so `bug-fix` and `add/fix` drop
/// entirely and `error-handling` keeps only `error`. A word that loses no piece
/// reaches [`search`] unchanged. Pieces are compared as written, not by stem,
/// so `settings` and `tasks` stay in the query.
fn filter_task_text(corpus: &Corpus, task: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for raw in task.split_whitespace() {
        let word = trim_task_word(raw);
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
    kept.join(" ")
}

/// Return `query` followed by the terms of each [`TASK_PHRASES`] entry in
/// `task`.
///
/// A phrase matches when its words occur in order as whole words inside one
/// clause of `task`. Case is ignored. Clauses end at every character that
/// [`stays_in_clause`] rejects, such as `,`, `.`, `(`, a spaced dash and the
/// line break before a blank line, so neither `thread, safe` nor
/// `thread - safe` matches `thread safe`. Inside a clause, words split at
/// every non-alphanumeric character, so `Thread-Safe` matches the phrase
/// `thread safe`, and the text `thread safety` does not. Returns `query`
/// unchanged when no phrase matches.
fn add_phrase_terms(task: &str, mut query: String) -> String {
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
            .any(|words| words.windows(phrase.len()).any(|window| window == phrase));
        if !found {
            continue;
        }
        for term in entry.terms {
            if !query.is_empty() {
                query.push(' ');
            }
            query.push_str(term);
        }
    }
    query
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

/// Add one reason to a guideline entry when it is not already present.
fn add_reason(reasons: &mut HashMap<String, Vec<String>>, id: &str, reason: &str) {
    let entry = reasons.entry(id.to_owned()).or_default();
    if !entry.iter().any(|existing| existing == reason) {
        entry.push(reason.to_owned());
    }
}

/// Apply every rule whose signal was detected.
fn apply_signals(
    corpus: &Corpus,
    detected: &[Signal],
    expand: bool,
    guideline_reasons: &mut HashMap<String, Vec<String>>,
    topic_reasons: &mut HashMap<String, Vec<String>>,
) {
    for rule in RULES {
        if !detected.contains(&rule.signal) {
            continue;
        }
        for target in rule.targets {
            match *target {
                Target::Guideline(id) => {
                    if let Some(guideline) = corpus.guideline(id) {
                        add_reason(guideline_reasons, guideline.id.as_str(), rule.reason);
                    }
                }
                Target::Section(slug) => {
                    if let Some(section) = corpus.section_by_slug(slug) {
                        if expand {
                            for guideline in &section.guidelines {
                                add_reason(guideline_reasons, guideline.id.as_str(), rule.reason);
                            }
                        } else {
                            add_reason(topic_reasons, &section.slug(), rule.reason);
                        }
                    }
                }
            }
        }
    }
}

/// Order selected topic entries by reason count, then upstream section order.
fn build_topics(corpus: &Corpus, reasons: &HashMap<String, Vec<String>>) -> Vec<RouteTopic> {
    let mut topics: Vec<(usize, RouteTopic)> = Vec::new();
    for (order, section) in corpus.sections().iter().enumerate() {
        let slug = section.slug();
        let Some(entry_reasons) = reasons.get(&slug) else {
            continue;
        };
        if entry_reasons.is_empty() {
            continue;
        }
        topics.push((
            order,
            RouteTopic {
                slug,
                title: section.title.clone(),
                count: section.guidelines.len(),
                reasons: entry_reasons.clone(),
            },
        ));
    }
    topics.sort_by(|left, right| {
        right
            .1
            .reasons
            .len()
            .cmp(&left.1.reasons.len())
            .then_with(|| left.0.cmp(&right.0))
    });
    topics.into_iter().map(|(_, topic)| topic).collect()
}

/// Order selected entries and append universal baseline entries.
fn build_entries(corpus: &Corpus, reasons: &HashMap<String, Vec<String>>) -> Vec<RouteEntry> {
    let mut selected: Vec<(usize, RouteEntry)> = Vec::new();
    for (order, guideline) in corpus.guidelines().enumerate() {
        let Some(entry_reasons) = reasons.get(guideline.id.as_str()) else {
            continue;
        };
        if entry_reasons.is_empty() {
            continue;
        }
        selected.push((
            order,
            RouteEntry {
                id: guideline.id.as_str().to_owned(),
                title: guideline.title.clone(),
                why: guideline.why.clone(),
                section: corpus.section_slug(&guideline.section),
                reasons: entry_reasons.clone(),
                baseline: false,
            },
        ));
    }
    selected.sort_by(|left, right| {
        right
            .1
            .reasons
            .len()
            .cmp(&left.1.reasons.len())
            .then_with(|| left.0.cmp(&right.0))
    });

    let mut entries = selected
        .into_iter()
        .map(|(_, entry)| entry)
        .collect::<Vec<_>>();
    if let Some(section) = corpus.section_by_slug("universal-guidelines") {
        let slug = section.slug();
        for guideline in &section.guidelines {
            entries.push(RouteEntry {
                id: guideline.id.as_str().to_owned(),
                title: guideline.title.clone(),
                why: guideline.why.clone(),
                section: slug.clone(),
                reasons: Vec::new(),
                baseline: true,
            });
        }
    }
    entries
}

#[cfg(test)]
mod task_phrase_tests {
    use super::{TASK_PHRASES, TASK_STOP_WORDS, add_phrase_terms};
    use crate::corpus::corpus;
    use crate::search::{SearchOptions, search};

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
    fn every_task_phrase_keeps_a_word_outside_the_stop_list() {
        for entry in TASK_PHRASES {
            assert!(
                entry
                    .phrase
                    .split(' ')
                    .any(|word| !TASK_STOP_WORDS.contains(&word)),
                "phrase {:?} would leave a lone term in the query",
                entry.phrase
            );
        }
    }

    #[test]
    fn phrases_match_whole_words_inside_one_clause() {
        assert_eq!(
            add_phrase_terms("make it Thread-Safe!", "make".to_owned()),
            "make send"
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
            assert_eq!(
                add_phrase_terms(task, String::new()),
                terms,
                "task: {task:?}"
            );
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
                add_phrase_terms(task, "query".to_owned()),
                "query",
                "task: {task:?}"
            );
        }
    }
}
