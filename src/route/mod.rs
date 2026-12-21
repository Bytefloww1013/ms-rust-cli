//! Evidence-based routing from task text, source files, and repositories.

mod rules;
mod signals;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use glob::{MatchOptions, Pattern};
use toml::{Table, Value};

use crate::corpus::{Corpus, GuidelineId};
use crate::error::CliError;
use crate::search::{SearchOptions, exact_id_matches, matched_query_words, search, trim_id_word};

use rules::{RULES, Signal, Target};
use signals::{Manifest, ParsedManifest};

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

/// Maximum number of `.rs` files read during one repository scan.
pub(crate) const MAX_RS_FILES: usize = 2000;

/// Maximum size in bytes of a file read during a repository scan.
const MAX_FILE_BYTES: u64 = 1_000_000;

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

    let mut detected = Vec::new();
    let mut warnings = Vec::new();
    for path in &request.files {
        let text = read_file(path)?;
        collect_file_signals(path, &text, &mut detected, &mut warnings);
    }

    let mut truncated_rs_files = false;
    if let Some(repo) = &request.repo {
        let mut scan = RepoSignals {
            signals: Vec::new(),
            rs_files: 0,
            truncated: false,
            warnings: Vec::new(),
        };
        scan_repo(repo, &mut scan)?;
        detected.extend(scan.signals);
        truncated_rs_files = scan.truncated;
        warnings.extend(scan.warnings);
    }

    apply_signals(
        corpus,
        &detected,
        request.expand,
        &mut guideline_reasons,
        &mut topic_reasons,
    );
    let entries = build_entries(corpus, &guideline_reasons);
    let topics = build_topics(corpus, &topic_reasons);
    Ok(RouteResult {
        entries,
        topics,
        truncated_rs_files,
        warnings,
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

/// Read a file as UTF-8 text, naming the path on failure.
fn read_file(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|error| {
        let message = format!("cannot read {}: {error}", path.display());
        CliError::file_io(message, error)
    })
}

/// Detect signals in one explicit `--file` input.
fn collect_file_signals(
    path: &Path,
    text: &str,
    signals: &mut Vec<Signal>,
    warnings: &mut Vec<String>,
) {
    let is_manifest = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "Cargo.toml");
    if is_manifest {
        collect_manifest_signals(path, text, signals, warnings);
    } else {
        signals.extend(signals::source_signals(text));
        if is_in_tests_directory(path) {
            signals.push(Signal::TestsDirectory);
        }
    }
}

/// Add manifest signals for `text`, warning once when its TOML does not parse.
fn collect_manifest_signals(
    path: &Path,
    text: &str,
    signals: &mut Vec<Signal>,
    warnings: &mut Vec<String>,
) {
    match signals::parse_manifest(text) {
        Ok(parsed) => {
            signals.extend(package_target_signals(&parsed.manifest, path.parent()));
            signals.extend(parsed.manifest.signals);
        }
        Err(error) => warnings.push(manifest_parse_warning(path, &error)),
    }
}

/// Format a one-line warning for manifest `path` that is not valid TOML.
fn manifest_parse_warning(path: &Path, error: &toml::de::Error) -> String {
    format!(
        "cannot parse {}: {}",
        path.display(),
        error.message().replace('\n', " ")
    )
}

/// Return `true` when the file's immediate parent directory is named `tests`.
fn is_in_tests_directory(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "tests")
}

/// Collect signals from a repository walk.
///
/// A root that holds a `Cargo.toml` reads it first and skips the files of
/// every nested package the manifest does not include. A root without a
/// manifest keeps scanning every crate under it.
fn scan_repo(root: &Path, state: &mut RepoSignals) -> Result<(), CliError> {
    let metadata = fs::metadata(root).map_err(|error| directory_error(root, error))?;
    if !metadata.is_dir() {
        return Err(CliError::file(format!(
            "not a directory: {}",
            root.display()
        )));
    }
    let read_dir = fs::read_dir(root).map_err(|error| directory_error(root, error))?;
    let manifest = scan_root_manifest(root, state);
    walk_entries(root, read_dir, true, manifest.as_ref(), state);
    Ok(())
}

/// Walk entries from one open repository directory in deterministic name order.
///
/// `included` tells whether the root manifest includes the package that owns
/// `dir`. The walk reads files only in included packages, but it still
/// descends through other packages to reach included packages nested in them.
fn walk_entries(
    dir: &Path,
    read_dir: fs::ReadDir,
    included: bool,
    manifest: Option<&RootManifest>,
    state: &mut RepoSignals,
) {
    let mut entries = Vec::new();
    for entry in read_dir {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(error) => state
                .warnings
                .push(format!("skipped directory {}: {error}", dir.display())),
        }
    }
    entries.sort_by_key(fs::DirEntry::file_name);

    for entry in entries {
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                state
                    .warnings
                    .push(format!("skipped {}: {error}", path.display()));
                continue;
            }
        };
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if file_type.is_dir() {
            if name == "target" || name.starts_with('.') {
                continue;
            }
            let included = package_included(manifest, &path).unwrap_or(included);
            match fs::read_dir(&path) {
                Ok(child_dir) => {
                    if included && name == "tests" {
                        state.signals.push(Signal::TestsDirectory);
                    }
                    walk_entries(&path, child_dir, included, manifest, state);
                }
                Err(error) => {
                    state
                        .warnings
                        .push(format!("skipped directory {}: {error}", path.display()));
                }
            }
        } else if included && file_type.is_file() {
            if manifest.is_some_and(|manifest| manifest.path == path) {
                continue;
            }
            scan_file(&path, &name, metadata.len(), state);
        }
    }
}

/// Scan one repository file when its name, type, and size qualify.
fn scan_file(path: &Path, name: &str, size: u64, state: &mut RepoSignals) {
    if name == "Cargo.toml" {
        if size > MAX_FILE_BYTES {
            return;
        }
        let Some(text) = read_repo_file(path, &mut state.warnings) else {
            return;
        };
        collect_manifest_signals(path, &text, &mut state.signals, &mut state.warnings);
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        if size > MAX_FILE_BYTES {
            return;
        }
        if state.rs_files >= MAX_RS_FILES {
            state.truncated = true;
            return;
        }
        let Some(text) = read_repo_file(path, &mut state.warnings) else {
            return;
        };
        state.rs_files += 1;
        state.signals.extend(signals::source_signals(&text));
    }
}

/// Read a repository file as UTF-8, recording a warning instead of failing.
fn read_repo_file(path: &Path, warnings: &mut Vec<String>) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) => {
            warnings.push(format!("skipped {}: {error}", path.display()));
            None
        }
    }
}

/// Root `Cargo.toml` read before the repository walk.
#[derive(Debug)]
struct RootManifest {
    /// Path of the root manifest as the walk reaches it.
    path: PathBuf,
    /// Packages the root manifest includes.
    scope: RepoScope,
}

/// Read the root manifest and record the packages it includes.
///
/// Returns `None` when the root holds no `Cargo.toml`. A root manifest that
/// cannot be read or parsed still counts as present, so the walk skips nested
/// packages that it cannot prove are included. A broken symlink counts as a
/// manifest that cannot be read.
fn scan_root_manifest(root: &Path, state: &mut RepoSignals) -> Option<RootManifest> {
    let path = root.join("Cargo.toml");
    let present = match fs::metadata(&path) {
        Ok(metadata) => metadata.is_file(),
        Err(_) => fs::symlink_metadata(&path).is_ok(),
    };
    if !present {
        return None;
    }
    let real_root = fs::canonicalize(root).unwrap_or_else(|_| normalize_path(root));
    let scope = match root_manifest_text(&path, &mut state.warnings) {
        Some(text) => match signals::parse_manifest(&text) {
            Ok(ParsedManifest { table, manifest }) => {
                state
                    .signals
                    .extend(package_target_signals(&manifest, Some(root)));
                state.signals.extend(manifest.signals);
                RepoScope::from_table(&table, root, real_root, &mut state.warnings)
            }
            Err(error) => {
                state.warnings.push(format!(
                    "cannot parse root manifest {}: {}; skipped its signals and nested packages",
                    path.display(),
                    error.message().replace('\n', " ")
                ));
                RepoScope::empty(root, real_root)
            }
        },
        None => RepoScope::empty(root, real_root),
    };
    Some(RootManifest { path, scope })
}

/// Read the root manifest text, recording a warning when it cannot be read.
fn root_manifest_text(path: &Path, warnings: &mut Vec<String>) -> Option<String> {
    let text = fs::metadata(path).and_then(|metadata| {
        if metadata.len() > MAX_FILE_BYTES {
            Ok(None)
        } else {
            fs::read_to_string(path).map(Some)
        }
    });
    match text {
        Ok(Some(text)) => Some(text),
        Ok(None) => {
            warnings.push(format!(
                "cannot read root manifest {}: larger than {MAX_FILE_BYTES} bytes; skipped its signals and nested packages",
                path.display()
            ));
            None
        }
        Err(error) => {
            warnings.push(format!(
                "cannot read root manifest {}: {error}; skipped its signals and nested packages",
                path.display()
            ));
            None
        }
    }
}

/// Return whether the root manifest includes the package in `dir`.
///
/// Returns `None` when `dir` holds no package or the root has no manifest, so
/// `dir` belongs to the same package as its parent.
fn package_included(manifest: Option<&RootManifest>, dir: &Path) -> Option<bool> {
    let manifest = manifest?;
    has_file(&dir.join("Cargo.toml")).then(|| manifest.scope.includes(dir))
}

/// Glob options for `[workspace] members`, as Cargo expands them.
///
/// Cargo matches one directory level per pattern segment, so `*` and `?`
/// never match a `/`. `walk_entries` still skips dot-directories, so it never
/// scans a `.hidden` crate even though `require_literal_leading_dot: false`
/// lets `*` match its name.
const MEMBER_GLOB: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// Manifest tables whose entries are dependencies, in the package and in
/// each `[target.<cfg>]` table.
///
/// The `_` spellings are the older names that Cargo still reads before the
/// 2024 edition.
const DEPENDENCY_TABLES: &[&str] = &[
    "dependencies",
    "dev-dependencies",
    "dev_dependencies",
    "build-dependencies",
    "build_dependencies",
];

/// Packages that the root manifest includes in the repository.
#[derive(Debug)]
struct RepoScope {
    /// Repository root as the walk reaches it.
    walk_root: PathBuf,
    /// `walk_root` with symlinks resolved; manifest paths resolve against it.
    root: PathBuf,
    /// `[workspace] members` globs, relative to `root`.
    members: Vec<Pattern>,
    /// `[workspace] members` entries as directories; a package inside one is
    /// not excluded, as in Cargo.
    member_dirs: Vec<PathBuf>,
    /// `[workspace] exclude` directories; every package inside one is excluded.
    exclude: Vec<PathBuf>,
    /// Directories named by path dependencies, which are always included.
    dependencies: Vec<PathBuf>,
}

impl RepoScope {
    /// Build a scope that includes no nested package.
    fn empty(walk_root: &Path, root: PathBuf) -> Self {
        Self {
            walk_root: walk_root.to_path_buf(),
            root,
            members: Vec::new(),
            member_dirs: Vec::new(),
            exclude: Vec::new(),
            dependencies: Vec::new(),
        }
    }

    /// Read the scope from root manifest `table`.
    ///
    /// Reads `[workspace] members` and `exclude`, and the `path` of every
    /// dependency in the dependency tables, `[target.<cfg>]` tables and
    /// `[workspace.dependencies]`. A member glob that does not parse adds a
    /// warning.
    fn from_table(
        manifest: &Table,
        walk_root: &Path,
        root: PathBuf,
        warnings: &mut Vec<String>,
    ) -> Self {
        let mut scope = Self::empty(walk_root, root);
        let workspace = manifest.get("workspace").and_then(Value::as_table);
        for member in workspace_strings(workspace, "members") {
            let dir = scope.resolve(member);
            if let Ok(relative) = dir.strip_prefix(&scope.root) {
                match Pattern::new(&relative.to_string_lossy()) {
                    Ok(pattern) => {
                        scope.members.push(pattern);
                        scope.member_dirs.push(dir);
                    }
                    Err(error) => warnings.push(format!(
                        "skipped workspace member {member:?} in {}: {error}",
                        walk_root.join("Cargo.toml").display()
                    )),
                }
            }
        }
        for exclude in workspace_strings(workspace, "exclude") {
            let dir = scope.resolve(exclude);
            scope.exclude.push(dir);
        }
        for path in dependency_paths(manifest) {
            let dir = scope.resolve(path);
            scope.dependencies.push(dir);
        }
        scope
    }

    /// Resolve a manifest path against the root directory.
    fn resolve(&self, path: &str) -> PathBuf {
        normalize_path(&self.root.join(path))
    }

    /// Return `true` when the root manifest includes the package in `dir`.
    ///
    /// `dir` is a path the walk reached from `walk_root`. A path dependency
    /// is always included. A workspace member must match a `members` glob and
    /// sit outside every `exclude` directory, unless a `members` entry names
    /// it or a directory above it.
    fn includes(&self, dir: &Path) -> bool {
        let Ok(relative) = dir.strip_prefix(&self.walk_root) else {
            return false;
        };
        let dir = self.root.join(relative);
        if self.dependencies.contains(&dir) {
            return true;
        }
        let excluded = self.exclude.iter().any(|exclude| dir.starts_with(exclude))
            && !self
                .member_dirs
                .iter()
                .any(|member| dir.starts_with(member));
        !excluded
            && self
                .members
                .iter()
                .any(|pattern| pattern.matches_path_with(relative, MEMBER_GLOB))
    }
}

/// Return the strings in the `key` array of the `[workspace]` table.
fn workspace_strings<'a>(workspace: Option<&'a Table>, key: &str) -> impl Iterator<Item = &'a str> {
    workspace
        .and_then(|workspace| workspace.get(key))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// Return the `path` of every dependency that the manifest declares.
fn dependency_paths(manifest: &Table) -> impl Iterator<Item = &str> {
    let targets = manifest
        .get("target")
        .and_then(Value::as_table)
        .into_iter()
        .flat_map(Table::values)
        .filter_map(Value::as_table);
    let workspace = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(Value::as_table);
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|table| {
            DEPENDENCY_TABLES
                .iter()
                .filter_map(|key| table.get(*key).and_then(Value::as_table))
        })
        .chain(workspace)
        .flat_map(Table::values)
        .filter_map(|dependency| dependency.get("path").and_then(Value::as_str))
}

/// Remove `.` and `..` components from `path` without touching the file system.
///
/// A `..` removes the component before it. A `..` at the start of a relative
/// path stays, and a `..` right after the root is dropped.
fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::Normal(_)) => {
                    normalized.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => normalized.push(component.as_os_str()),
            },
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

/// Return layout signals for a package manifest in `dir`.
fn package_target_signals(manifest: &Manifest, dir: Option<&Path>) -> Vec<Signal> {
    let is_package = manifest.has_package || manifest.has_lib_table || manifest.has_bin_table;
    if !is_package {
        return Vec::new();
    }
    let has_lib =
        manifest.has_lib_table || dir.is_some_and(|dir| is_regular_file(&dir.join("src/lib.rs")));
    if has_lib {
        return vec![Signal::LibraryTarget];
    }
    let has_bin =
        manifest.has_bin_table || dir.is_some_and(|dir| is_regular_file(&dir.join("src/main.rs")));
    if has_bin {
        return vec![Signal::BinaryOnly];
    }
    Vec::new()
}

/// Return `true` when `path` is a regular file and not a symlink.
fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

/// Return `true` when `path` is a file, following symlinks.
fn has_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Map an I/O failure on a directory to a path-naming error.
fn directory_error(path: &Path, error: io::Error) -> CliError {
    let message = format!("cannot read directory {}: {error}", path.display());
    CliError::file_io(message, error)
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

/// Signals and file count collected during a repository scan.
struct RepoSignals {
    /// Detected signals in encounter order.
    signals: Vec<Signal>,
    /// Number of `.rs` files read so far.
    rs_files: usize,
    /// Whether another `.rs` file was skipped after the cap.
    truncated: bool,
    /// One-line warnings for entries skipped during the walk.
    warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{
        RepoScope, collect_file_signals, collect_manifest_signals, manifest_parse_warning,
        normalize_path,
    };

    /// Build the scope for `text` as the manifest of a repository that the walk
    /// reaches as `repo` and that resolves to `/work/repo`.
    fn scope(text: &str) -> (RepoScope, Vec<String>) {
        let table = toml::from_str::<toml::Table>(text).expect("test manifest is valid TOML");
        let mut warnings = Vec::new();
        let scope = RepoScope::from_table(
            &table,
            Path::new("repo"),
            PathBuf::from("/work/repo"),
            &mut warnings,
        );
        (scope, warnings)
    }

    /// Return `true` when `scope` includes the package in `relative`.
    fn includes(scope: &RepoScope, relative: &str) -> bool {
        scope.includes(&Path::new("repo").join(relative))
    }

    #[test]
    fn normalize_path_removes_dots_and_keeps_leading_parents() {
        for (path, expected) in [
            ("../../Cargo.toml", "../../Cargo.toml"),
            ("sub/../helper", "helper"),
            ("./a/./b", "a/b"),
            ("a/../../b", "../b"),
            ("/a/b/../c", "/a/c"),
            ("/..", "/"),
            ("/a/../../b", "/b"),
        ] {
            assert_eq!(
                normalize_path(Path::new(path)),
                PathBuf::from(expected),
                "{path}"
            );
        }
    }

    #[test]
    fn path_dependencies_come_only_from_dependency_tables() {
        let (scope, warnings) = scope(
            r#"
[package]
name = "root"

[package.metadata.demo]
path = "meta"

[lib]
path = "src/lib.rs"

[[bin]]
name = "tool"
path = "src/main.rs"

[workspace.metadata]
fixture = { path = "workspace-meta" }

[dependencies]
inline = { path = "inline" }
dotted.path = "dotted"
version-only = "1"
nested = { version = "1", features = { path = "nested-feature" } }

[dependencies.table]
path = "table"

[dev-dependencies]
dev = { path = "dev" }

[build-dependencies]
build = { path = "build" }

[target.'cfg(unix)'.dependencies]
unix = { path = "unix" }

[target.'cfg(windows)'.dev-dependencies]
windows-dev = { path = "windows-dev" }

[workspace.dependencies]
shared = { path = "shared" }

[patch.crates-io]
patched = { path = "patched" }
"#,
        );
        assert_eq!(warnings, Vec::<String>::new());
        for dir in [
            "inline",
            "dotted",
            "table",
            "dev",
            "build",
            "unix",
            "windows-dev",
            "shared",
        ] {
            assert!(includes(&scope, dir), "{dir} should be included");
        }
        for dir in [
            "meta",
            "workspace-meta",
            "src/lib.rs",
            "src/main.rs",
            "version-only",
            "nested-feature",
            "patched",
        ] {
            assert!(!includes(&scope, dir), "{dir} should be skipped");
        }
    }

    #[test]
    fn workspace_tables_in_strings_and_dotted_keys_follow_toml() {
        let (quoted, _) = scope(
            "[package]\nname = \"root\"\ndescription = \"\"\"\n[workspace]\nmembers = [\"vendor\"]\n\"\"\"\n",
        );
        assert!(!includes(&quoted, "vendor"));

        let (dotted, _) = scope("workspace.members = [\"crates/*\"]\n");
        assert!(includes(&dotted, "crates/a"));

        let (multi_line, _) = scope(
            "[workspace]\nmembers = [\n    \"crates/*\", # comment with ] and '\n    'tools/x',\n]\n",
        );
        assert!(includes(&multi_line, "crates/a"));
        assert!(includes(&multi_line, "tools/x"));
    }

    #[test]
    fn member_globs_match_one_directory_level_per_segment() {
        let (scope, warnings) = scope(
            "[workspace]\nmembers = [\"crates/*\", \"tools/[ab]?\", \"deep/**/leaf\", \"./dot/x\"]\n",
        );
        assert_eq!(warnings, Vec::<String>::new());
        for dir in [
            "crates/a",
            "tools/a1",
            "tools/bz",
            "deep/leaf",
            "deep/x/y/leaf",
            "dot/x",
        ] {
            assert!(includes(&scope, dir), "{dir} should match");
        }
        for dir in [
            "crates/a/b",
            "crates",
            "tools/c1",
            "tools/a",
            "deep/x/other",
            "other/a",
        ] {
            assert!(!includes(&scope, dir), "{dir} should not match");
        }
    }

    #[test]
    fn exclude_skips_every_package_inside_the_directory() {
        let (scope, _) = scope(
            "[workspace]\nmembers = [\"crates/*\", \"crates/*/inner\"]\nexclude = [\"crates/excluded\"]\n",
        );
        assert!(includes(&scope, "crates/included"));
        assert!(includes(&scope, "crates/included/inner"));
        assert!(!includes(&scope, "crates/excluded"));
        assert!(!includes(&scope, "crates/excluded/inner"));
    }

    #[test]
    fn exclude_is_a_directory_not_a_glob() {
        let (scope, _) =
            scope("[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/ex*\"]\n");
        assert!(includes(&scope, "crates/excluded"));
    }

    #[test]
    fn member_directories_and_path_dependencies_override_exclude() {
        let (scope, _) = scope(
            "[workspace]\nmembers = [\"crates/*\", \"crates/kept\"]\nexclude = [\"crates\", \"vendor\"]\n\n\
             [dependencies]\nhelper = { path = \"vendor/helper\" }\n",
        );
        assert!(includes(&scope, "crates/kept"));
        assert!(!includes(&scope, "crates/other"));
        assert!(includes(&scope, "vendor/helper"));
        assert!(!includes(&scope, "vendor/other"));
    }

    #[test]
    fn members_outside_the_root_or_with_a_bad_glob_do_not_override_exclude() {
        let (parent, _) =
            scope("[workspace]\nmembers = [\"crates/*\", \"..\"]\nexclude = [\"crates/probe\"]\n");
        assert!(!includes(&parent, "crates/probe"));
        assert!(includes(&parent, "crates/other"));

        let (bad_glob, _) = scope(
            "[workspace]\nmembers = [\"crates/[a\", \"crates/*\"]\nexclude = [\"crates/[a\"]\n",
        );
        assert!(!includes(&bad_glob, "crates/[a"));
        assert!(includes(&bad_glob, "crates/b"));
    }

    #[test]
    fn entries_resolve_against_the_real_root() {
        let (scope, _) = scope(
            "[workspace]\nmembers = [\"../../*\", \"../repo/crates/*\"]\n\n\
             [dependencies]\nescape = { path = \"../../sub\" }\nback = { path = \"../repo/back\" }\n",
        );
        assert!(!includes(&scope, "sub"));
        assert!(includes(&scope, "crates/a"));
        assert!(includes(&scope, "back"));
        assert!(!scope.includes(&Path::new("elsewhere").join("crates/a")));
    }

    #[test]
    fn repeated_double_star_globs_fail_without_backtracking_forever() {
        // A literal between the `**` segments stops `glob` from merging them,
        // so each `**` can take any number of the `a` directories.
        let pattern = ["**/a"; 12].join("/");
        let (scope, _) = scope(&format!("[workspace]\nmembers = [\"{pattern}/x\"]\n"));
        let deep = ["a"; 30].join("/");
        assert!(!includes(&scope, &deep));
        assert!(includes(&scope, &format!("{deep}/x")));
    }

    #[test]
    fn invalid_toml_warning_names_the_file_and_toml_error() {
        let error =
            super::signals::parse_manifest("[dependencies\nhelper = { path = \"helper\" }\n")
                .expect_err("invalid manifest must fail to parse");
        let warning = manifest_parse_warning(Path::new("repo/Cargo.toml"), &error);
        assert_eq!(warning.lines().count(), 1, "{warning}");
        assert!(warning.contains("repo/Cargo.toml"), "{warning}");
        assert!(
            warning.contains(&error.message().replace('\n', " ")),
            "{warning}"
        );
    }

    #[test]
    fn invalid_manifest_collectors_warn_once_with_the_path_and_keep_other_signals() {
        let invalid = "[package]\nname = \"broken-sys\"\n\n[features]\n\n[dependencies\n";
        let mut signals = Vec::new();
        let mut warnings = Vec::new();
        collect_file_signals(
            Path::new("/work/Cargo.toml"),
            invalid,
            &mut signals,
            &mut warnings,
        );
        collect_manifest_signals(
            Path::new("/work/crates/nested/Cargo.toml"),
            invalid,
            &mut signals,
            &mut warnings,
        );
        collect_file_signals(
            Path::new("/work/src/lib.rs"),
            "pub unsafe fn kept() {}\n",
            &mut signals,
            &mut warnings,
        );
        assert!(signals.contains(&crate::route::rules::Signal::UnsafeCode));
        assert!(!signals.contains(&crate::route::rules::Signal::SysCrate));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("/work/Cargo.toml"), "{warnings:?}");
        assert!(
            warnings[1].contains("/work/crates/nested/Cargo.toml"),
            "{warnings:?}"
        );
        for warning in &warnings {
            assert_eq!(warning.lines().count(), 1, "{warning}");
            assert!(warning.contains("cannot parse"), "{warning}");
        }
    }

    #[test]
    fn bad_member_glob_adds_a_warning() {
        let (bad_glob, warnings) = scope("[workspace]\nmembers = [\"crates/[a\", \"crates/b\"]\n");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("crates/[a"), "{warnings:?}");
        assert!(includes(&bad_glob, "crates/b"));
    }

    #[test]
    fn root_manifest_warnings_name_the_failure_path_and_skipped_signals_and_nested_packages() {
        use std::fs;
        use std::time::{SystemTime, UNIX_EPOCH};

        use super::{MAX_FILE_BYTES, RepoSignals, root_manifest_text, scan_root_manifest};

        fn assert_root_warning(warning: &str, path: &Path, cause: &str) {
            assert_eq!(warning.lines().count(), 1, "{warning}");
            assert!(
                warning.starts_with("cannot "),
                "warning must lead with the root manifest failure: {warning}"
            );
            assert!(warning.contains("root manifest"), "{warning}");
            assert!(warning.contains(&path.display().to_string()), "{warning}");
            assert!(warning.contains(cause), "{warning}");
            assert!(
                warning.contains("skipped its signals and nested packages"),
                "{warning}"
            );
            assert!(
                !warning.starts_with("skipped nested packages:"),
                "{warning}"
            );
        }

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock is after the Unix epoch")
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "msrust-root-manifest-warning-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&base).expect("creates test directory");

        let missing = base.join("missing-Cargo.toml");
        let mut warnings = Vec::new();
        assert!(root_manifest_text(&missing, &mut warnings).is_none());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_root_warning(&warnings[0], &missing, "cannot read");

        let oversized = base.join("oversized-Cargo.toml");
        fs::write(&oversized, vec![b'#'; (MAX_FILE_BYTES + 1) as usize])
            .expect("writes oversized manifest");
        warnings.clear();
        assert!(root_manifest_text(&oversized, &mut warnings).is_none());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_root_warning(
            &warnings[0],
            &oversized,
            &format!("larger than {MAX_FILE_BYTES} bytes"),
        );

        let invalid_root = base.join("invalid-repo");
        fs::create_dir_all(&invalid_root).expect("creates invalid root");
        let invalid_manifest = invalid_root.join("Cargo.toml");
        fs::write(
            &invalid_manifest,
            "[package]\nname = \"root\"\n\n[dependencies\n",
        )
        .expect("writes invalid root manifest");
        let mut state = RepoSignals {
            signals: Vec::new(),
            rs_files: 0,
            truncated: false,
            warnings: Vec::new(),
        };
        assert!(scan_root_manifest(&invalid_root, &mut state).is_some());
        assert_eq!(state.warnings.len(), 1, "{:?}", state.warnings);
        assert_root_warning(&state.warnings[0], &invalid_manifest, "cannot parse");

        fs::remove_dir_all(&base).expect("removes test directory");
    }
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
