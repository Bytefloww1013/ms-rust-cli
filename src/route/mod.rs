//! Evidence-based routing from task text, source files, and repositories.

mod rules;
mod signals;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::corpus::{Corpus, Guideline};
use crate::error::CliError;
use crate::search::{SearchOptions, search};

use rules::{RULES, Signal, Target};
use signals::Manifest;

/// Maximum number of task search hits that route to guidelines.
const TASK_HITS: usize = 5;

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
    if let Some(repo) = &request.repo {
        let mut scan = RepoSignals {
            signals: Vec::new(),
            rs_files: 0,
            truncated: false,
        };
        scan_repo(repo, &mut scan)?;
        detected.extend(scan.signals);
        truncated_rs_files = scan.truncated;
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
    })
}

/// Add reasons for the top ranked search hits for task text.
fn add_task_reasons(corpus: &Corpus, task: &str, reasons: &mut HashMap<String, Vec<String>>) {
    let options = SearchOptions {
        limit: TASK_HITS,
        topic: None,
    };
    for hit in search(corpus, task, &options) {
        let words = matched_task_words(task, hit.guideline);
        let reason = if words.is_empty() {
            format!("task text matches: {}", task.trim())
        } else {
            format!("task text matches: {}", words.join(" "))
        };
        add_reason(reasons, hit.guideline.id.as_str(), &reason);
    }
}

/// Short common English words omitted from task match reasons.
const TASK_STOP_WORDS: &[&str] = &[
    "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "had", "has", "have", "in",
    "into", "is", "it", "its", "of", "on", "or", "that", "the", "this", "to", "with",
];

/// Return task words that occur in the matched guideline text.
fn matched_task_words(task: &str, guideline: &Guideline) -> Vec<String> {
    let haystack = format!(
        "{} {} {} {}",
        guideline.id.as_str(),
        guideline.title,
        guideline.why,
        guideline.body
    )
    .to_lowercase();
    let haystack_words: HashSet<&str> = haystack
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    let mut words = Vec::new();
    for raw in task.split_whitespace() {
        let word = raw.trim_matches(|ch: char| !(ch.is_alphanumeric() || ch == '-' || ch == '_'));
        if word.chars().count() < 2 {
            continue;
        }
        let lower = word.to_lowercase();
        if TASK_STOP_WORDS.contains(&lower.as_str()) {
            continue;
        }
        let matched = if lower.contains('-') || lower.contains('_') {
            haystack.contains(&lower)
        } else {
            haystack_words.contains(lower.as_str())
        };
        if matched && !words.contains(&lower) {
            words.push(lower);
        }
    }
    words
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
fn scan_repo(root: &Path, state: &mut RepoSignals) -> Result<(), CliError> {
    let metadata = fs::metadata(root).map_err(|error| directory_error(root, error))?;
    if !metadata.is_dir() {
        return Err(CliError::file(format!(
            "not a directory: {}",
            root.display()
        )));
    }
    walk_directory(root, state)
}

/// Walk one repository directory in deterministic name order.
fn walk_directory(dir: &Path, state: &mut RepoSignals) -> Result<(), CliError> {
    let read_dir = fs::read_dir(dir).map_err(|error| directory_error(dir, error))?;
    let mut entries = Vec::new();
    for entry in read_dir {
        entries.push(entry.map_err(|error| directory_error(dir, error))?);
    }
    entries.sort_by_key(fs::DirEntry::file_name);

    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|error| file_error(&path, error))?;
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
            if name == "tests" {
                state.signals.push(Signal::TestsDirectory);
            }
            walk_directory(&path, state)?;
        } else if file_type.is_file() {
            scan_file(&path, &name, metadata.len(), state)?;
        }
    }
    Ok(())
}

/// Scan one repository file when its name, type, and size qualify.
fn scan_file(path: &Path, name: &str, size: u64, state: &mut RepoSignals) -> Result<(), CliError> {
    if name == "Cargo.toml" {
        if size > MAX_FILE_BYTES {
            return Ok(());
        }
        let text = read_file(path)?;
        let manifest = signals::parse_manifest(&text);
        state
            .signals
            .extend(package_target_signals(&manifest, path.parent()));
        state.signals.extend(manifest.signals);
    } else if path.extension().is_some_and(|extension| extension == "rs") {
        if size > MAX_FILE_BYTES {
            return Ok(());
        }
        if state.rs_files >= MAX_RS_FILES {
            state.truncated = true;
            return Ok(());
        }
        let text = read_file(path)?;
        state.rs_files += 1;
        state.signals.extend(signals::source_signals(&text));
    }
    Ok(())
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

/// Map an I/O failure on a file to a path-naming error.
fn file_error(path: &Path, error: io::Error) -> CliError {
    let message = format!("cannot read {}: {error}", path.display());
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
}
