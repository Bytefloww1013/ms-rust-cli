//! Evidence-based routing from task text, source files, and repositories.

mod rules;
mod signals;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::corpus::Corpus;
use crate::error::CliError;
use crate::search::{SearchOptions, exact_id_matches, matched_query_words, search};

use rules::{RULES, Signal, Target};
use signals::Manifest;

/// Maximum number of task search hits that route to guidelines.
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
/// `"refactor this function"`, `"finish the task"` and `"run the task"` quiet,
/// at the known cost of `M-LATEST-EDITION` for `"create a new crate"`,
/// `M-REGULAR-FN` for `"should this be a method or a function"` and
/// `M-YIELD-POINTS` for `"spawn a task on tokio"`, while `tasks` stays unlisted
/// so `"spawn tasks on tokio"` and other async work still reach
/// `M-YIELD-POINTS`.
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
    /// One-line warnings for unreadable or non-UTF-8 entries skipped during a repo walk.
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
    for path in &request.files {
        let text = read_file(path)?;
        collect_file_signals(path, &text, &mut detected);
    }

    let mut truncated_rs_files = false;
    let mut warnings = Vec::new();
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
        warnings = scan.warnings;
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
/// floor for the other hits.
fn add_task_reasons(corpus: &Corpus, task: &str, reasons: &mut HashMap<String, Vec<String>>) {
    let query = filter_task_text(corpus, task);
    if query.is_empty() {
        return;
    }
    let options = SearchOptions {
        limit: TASK_HITS,
        topic: None,
    };
    let hits = search(corpus, &query, &options);
    let named = exact_id_matches(&query);
    let top_score = hits.iter().map(|hit| hit.score).reduce(f64::max);
    let floor = top_score.map_or(TASK_MIN_SCORE, |top| {
        TASK_MIN_SCORE.max(top * TASK_SCORE_RATIO)
    });
    for hit in hits {
        if !named.contains(&hit.guideline.id) && hit.score < floor {
            continue;
        }
        let words = matched_query_words(&query, hit.guideline);
        if words.is_empty() {
            continue;
        }
        let reason = format!("task text matches: {}", words.join(" "));
        add_reason(reasons, hit.guideline.id.as_str(), &reason);
    }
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
        let word = raw.trim_matches(|ch: char| !(ch.is_alphanumeric() || ch == '-'));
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

/// Read a file as UTF-8 text, naming the path on failure.
fn read_file(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|error| {
        let message = format!("cannot read {}: {error}", path.display());
        CliError::file_io(message, error)
    })
}

/// Detect signals in one explicit `--file` input.
fn collect_file_signals(path: &Path, text: &str, signals: &mut Vec<Signal>) {
    let is_manifest = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "Cargo.toml");
    if is_manifest {
        let manifest = signals::parse_manifest(text);
        signals.extend(package_target_signals(&manifest, path.parent()));
        signals.extend(manifest.signals);
    } else {
        signals.extend(signals::source_signals(text));
        if is_in_tests_directory(path) {
            signals.push(Signal::TestsDirectory);
        }
    }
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
/// A root that holds a `Cargo.toml` reads it first and skips every nested
/// package the manifest does not include. A root without a manifest keeps
/// scanning every crate under it.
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
    walk_entries(root, read_dir, &manifest, state);
    Ok(())
}

/// Walk entries from one open repository directory in deterministic name order.
fn walk_entries(
    dir: &Path,
    read_dir: fs::ReadDir,
    manifest: &RootManifest,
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
            if skips_package(manifest, &path) {
                continue;
            }
            match fs::read_dir(&path) {
                Ok(child_dir) => {
                    if name == "tests" {
                        state.signals.push(Signal::TestsDirectory);
                    }
                    walk_entries(&path, child_dir, manifest, state);
                }
                Err(error) => {
                    state
                        .warnings
                        .push(format!("skipped directory {}: {error}", path.display()));
                }
            }
        } else if file_type.is_file() {
            if is_root_manifest(manifest, &path) {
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
        let manifest = signals::parse_manifest(&text);
        state
            .signals
            .extend(package_target_signals(&manifest, path.parent()));
        state.signals.extend(manifest.signals);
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

/// Root `Cargo.toml` facts read before the repository walk.
#[derive(Debug, Default)]
struct RootManifest {
    /// Normalized path of the root manifest, when the root holds one.
    path: Option<PathBuf>,
    /// Packages the root manifest includes; `None` when the root has no manifest.
    scope: Option<RepoScope>,
}

/// Read the root manifest and record the packages it includes.
///
/// A root manifest that cannot be read still counts as present, so the walk
/// skips nested packages that it cannot prove are included.
fn scan_root_manifest(root: &Path, state: &mut RepoSignals) -> RootManifest {
    let path = root.join("Cargo.toml");
    if !is_regular_file(&path) {
        return RootManifest::default();
    }
    let path = normalize_path(&path);
    let Some(text) = root_manifest_text(&path, &mut state.warnings) else {
        return RootManifest {
            path: Some(path),
            scope: Some(RepoScope::empty(root)),
        };
    };
    let manifest = signals::parse_manifest(&text);
    state
        .signals
        .extend(package_target_signals(&manifest, path.parent()));
    state.signals.extend(manifest.signals);
    RootManifest {
        path: Some(path),
        scope: Some(RepoScope::parse(&text, root)),
    }
}

/// Read the root manifest text, recording a warning when it is unreadable.
fn root_manifest_text(path: &Path, warnings: &mut Vec<String>) -> Option<String> {
    let size = fs::symlink_metadata(path).ok()?.len();
    if size > MAX_FILE_BYTES {
        return None;
    }
    read_repo_file(path, warnings)
}

/// Return `true` when `path` is the root manifest that the walk already read.
fn is_root_manifest(manifest: &RootManifest, path: &Path) -> bool {
    manifest
        .path
        .as_ref()
        .is_some_and(|root| normalize_path(path) == *root)
}

/// Return `true` when `dir` holds a package that the root manifest excludes.
fn skips_package(manifest: &RootManifest, dir: &Path) -> bool {
    let Some(scope) = &manifest.scope else {
        return false;
    };
    is_regular_file(&dir.join("Cargo.toml")) && !scope.includes(dir)
}

/// Packages that the root manifest includes in the repository.
#[derive(Debug)]
struct RepoScope {
    /// Normalized directory that holds the root manifest.
    root: PathBuf,
    /// `[workspace] members` glob patterns, relative to `root`.
    members: Vec<String>,
    /// `[workspace] exclude` glob patterns, relative to `root`.
    exclude: Vec<String>,
    /// Normalized directories named by `path = "..."` entries.
    paths: Vec<PathBuf>,
}

impl RepoScope {
    /// Build a scope that includes no nested package.
    fn empty(root: &Path) -> Self {
        Self {
            root: normalize_path(root),
            members: Vec::new(),
            exclude: Vec::new(),
            paths: Vec::new(),
        }
    }

    /// Read the scope from root manifest `text`.
    fn parse(text: &str, root: &Path) -> Self {
        let facts = ManifestScope::parse(text);
        let root = normalize_path(root);
        Self {
            members: facts
                .members
                .iter()
                .map(|pattern| normalize_glob(pattern))
                .collect(),
            exclude: facts
                .exclude
                .iter()
                .map(|pattern| normalize_glob(pattern))
                .collect(),
            paths: facts
                .paths
                .iter()
                .map(|path| normalize_path(&root.join(path)))
                .collect(),
            root,
        }
    }

    /// Return `true` when the root manifest includes the package in `dir`.
    ///
    /// A workspace member must match a `members` pattern and no `exclude`
    /// pattern. A path dependency counts as included on its own.
    fn includes(&self, dir: &Path) -> bool {
        let dir = normalize_path(dir);
        if self.paths.contains(&dir) {
            return true;
        }
        let Some(relative) = relative_path(&self.root, &dir) else {
            return false;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let excluded = self
            .exclude
            .iter()
            .any(|pattern| glob_matches(pattern, &relative));
        !excluded
            && self
                .members
                .iter()
                .any(|pattern| glob_matches(pattern, &relative))
    }
}

/// `[workspace]` lists and `path` entries read from a root manifest.
#[derive(Debug, Default, PartialEq, Eq)]
struct ManifestScope {
    /// `members` entries.
    members: Vec<String>,
    /// `exclude` entries.
    exclude: Vec<String>,
    /// Every `path = "..."` value.
    paths: Vec<String>,
}

impl ManifestScope {
    /// Parse the subset of TOML that the repository walk needs.
    ///
    /// Reads `[workspace]` table keys and every `path` value, including the
    /// ones inside an inline table such as `helper = { path = "helper" }`.
    fn parse(text: &str) -> Self {
        let mut scope = Self::default();
        let mut table = String::new();
        let mut lines = text.lines();
        while let Some(raw) = lines.next() {
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(header) = table_header(line) {
                table = header;
                continue;
            }
            let Some((key, value)) = split_assignment(line) else {
                continue;
            };
            let key = key.trim();
            let mut value = value.trim().to_owned();
            if value.starts_with('[') {
                while !brackets_balanced(&value) {
                    let Some(next) = lines.next() else {
                        break;
                    };
                    value.push(' ');
                    value.push_str(strip_comment(next).trim());
                }
            }
            if table == "workspace" {
                if key == "members" {
                    scope.members.extend(quoted_strings(&value));
                } else if key == "exclude" {
                    scope.exclude.extend(quoted_strings(&value));
                }
            }
            collect_path_values(key, &value, &mut scope.paths);
        }
        scope
    }
}

/// Return the table name when `line` is a `[table]` or `[[table]]` header.
fn table_header(line: &str) -> Option<String> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    Some(
        inner
            .trim_matches(|ch| ch == '[' || ch == ']')
            .trim()
            .to_owned(),
    )
}

/// Remove a trailing comment from one manifest line.
fn strip_comment(line: &str) -> &str {
    let end = find_unquoted(line, '#').unwrap_or(line.len());
    &line[..end]
}

/// Split one manifest line at the first `=` outside a string.
fn split_assignment(line: &str) -> Option<(&str, &str)> {
    let index = find_unquoted(line, '=')?;
    Some((&line[..index], &line[index + 1..]))
}

/// Return the byte index of the first `needle` outside a quoted string.
fn find_unquoted(text: &str, needle: char) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' && active == '"' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        if ch == needle {
            return Some(index);
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        }
    }
    None
}

/// Split `text` at every `separator` outside a quoted string.
fn split_unquoted(text: &str, separator: char) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(index) = find_unquoted(rest, separator) {
        pieces.push(&rest[..index]);
        rest = &rest[index + separator.len_utf8()..];
    }
    pieces.push(rest);
    pieces
}

/// Return `true` when every `[` in `value` closes before the end.
fn brackets_balanced(value: &str) -> bool {
    let mut depth = 0_usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in value.chars() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' && active == '"' {
                escaped = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth == 0
}

/// Collect every quoted string in `value`.
fn quoted_strings(value: &str) -> Vec<String> {
    let mut strings = Vec::new();
    let mut rest = value;
    while let Some(start) = rest.find(['"', '\'']) {
        let quote = rest[start..].chars().next().expect("quote character");
        let after = &rest[start + quote.len_utf8()..];
        let Some(end) = closing_quote(after, quote) else {
            break;
        };
        strings.push(after[..end].to_owned());
        rest = &after[end + quote.len_utf8()..];
    }
    strings
}

/// Return the byte index of the quote that closes a string at the front.
fn closing_quote(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' && quote == '"' {
            escaped = true;
        } else if ch == quote {
            return Some(index);
        }
    }
    None
}

/// Record `path` entries from a key/value line, including inline tables.
fn collect_path_values(key: &str, value: &str, paths: &mut Vec<String>) {
    let key = key.trim_matches(['"', '\'']);
    if key == "path" {
        if value.starts_with(['"', '\''])
            && let Some(path) = quoted_strings(value).first()
        {
            paths.push(path.clone());
        }
        return;
    }
    if value.starts_with('{') {
        let inner = value.trim_start_matches('{').trim_end_matches('}');
        for entry in split_unquoted(inner, ',') {
            if let Some((entry_key, entry_value)) = split_assignment(entry) {
                collect_path_values(entry_key.trim(), entry_value.trim(), paths);
            }
        }
    }
}

/// Remove `.` and `..` components from `path` without touching the file system.
fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() && !normalized.has_root() {
                    normalized.push(component.as_os_str());
                }
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

/// Normalize a manifest glob pattern to `/`-separated form.
fn normalize_glob(pattern: &str) -> String {
    normalize_path(Path::new(pattern))
        .to_string_lossy()
        .replace('\\', "/")
}

/// Return `dir` relative to `root` when `dir` is inside it.
fn relative_path(root: &Path, dir: &Path) -> Option<PathBuf> {
    let root_components: Vec<Component> = root.components().collect();
    let dir_components: Vec<Component> = dir.components().collect();
    let remainder = dir_components.strip_prefix(root_components.as_slice())?;
    let mut relative = PathBuf::new();
    for component in remainder {
        relative.push(component.as_os_str());
    }
    Some(relative)
}

/// Match a `/`-separated glob pattern against a `/`-separated relative path.
///
/// `*` and `?` match inside one path segment; a `**` segment matches any
/// number of segments.
fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    let path: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    match_segments(&pattern, &path)
}

/// Match path segments against pattern segments.
fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    let Some((segment, rest)) = pattern.split_first() else {
        return path.is_empty();
    };
    if *segment == "**" {
        return (0..=path.len()).any(|skip| match_segments(rest, &path[skip..]));
    }
    let Some((first, tail)) = path.split_first() else {
        return false;
    };
    segment_matches(segment, first) && match_segments(rest, tail)
}

/// Match one path segment against a glob segment with `*` and `?` wildcards.
fn segment_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut pattern_index, mut text_index) = (0, 0);
    let mut star = None;
    let mut star_text = 0;
    while text_index < text.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == '?' || pattern[pattern_index] == text[text_index])
        {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star = Some(pattern_index);
            star_text = text_index;
            pattern_index += 1;
        } else if let Some(star_index) = star {
            star_text += 1;
            text_index = star_text;
            pattern_index = star_index + 1;
        } else {
            return false;
        }
    }
    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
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
