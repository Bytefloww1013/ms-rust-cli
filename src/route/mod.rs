//! Evidence-based routing from task text, source files, and repositories.

mod manifest;
mod scan;
mod signals;

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::corpus::Corpus;
use crate::error::CliError;
use crate::search::{MatchProvenance, TaskMatch, task_matches};

use signals::{RULES, SignalSet, Target};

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

/// One selected guideline entry returned by routing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteEntry {
    /// Normalized guideline id, such as `M-UNSAFE`.
    pub id: String,
    /// Guideline title from the heading.
    pub title: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
    /// Slug of the section that contains the guideline.
    pub section: String,
    /// Every reason the guideline was selected.
    pub reasons: Vec<String>,
}

/// One baseline guideline entry returned by routing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteBaseline {
    /// Normalized guideline id, such as `M-DOCUMENTED-MAGIC`.
    pub id: String,
    /// Guideline title from the heading.
    pub title: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
    /// Slug of the section that contains the guideline.
    pub section: String,
}

/// One section entry selected by a section-level routing rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// Selected guidelines, selected topics, baseline guidelines, and scan status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteResult {
    /// Selected guidelines ordered by reason count, then upstream order.
    pub selected: Vec<RouteEntry>,
    /// Selected topics ordered by reason count, then upstream section order.
    pub topics: Vec<RouteTopic>,
    /// Universal baseline guidelines in upstream order.
    pub baseline: Vec<RouteBaseline>,
    /// Whether the repository scan hit the `.rs` file limit.
    #[serde(skip)]
    truncated_rs_files: bool,
    /// One-line warnings for unreadable, non-UTF-8, or unparseable inputs.
    #[serde(skip)]
    warnings: Vec<String>,
    /// Whether the request supplied only task text.
    #[serde(skip)]
    task_only: bool,
}

impl RouteResult {
    /// One-line diagnostics for stderr without the `msrust route: ` prefix.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<String> {
        let mut diagnostics = self.warnings.clone();
        if self.truncated_rs_files {
            diagnostics.push(format!(
                "stopped scanning .rs files after {} files",
                scan::MAX_RS_FILES
            ));
        }
        if self.task_only && self.selected.is_empty() && self.topics.is_empty() {
            diagnostics.push("no guidelines match the task".to_owned());
        }
        diagnostics
    }
}

/// Route a task, files, and a repository to ordered guidelines and topics.
///
/// Selected guideline entries sort by reason count, highest first, then
/// upstream guideline order. By default, rules targeting whole sections produce
/// `topics` entries sorted by reason count, highest first, then upstream
/// section order; when `request.expand` is `true`, section rules expand into
/// `selected` instead and `topics` is empty. Universal guidelines follow in
/// `baseline`.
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
/// assert!(!result.selected.is_empty());
/// ```
pub fn route(corpus: &Corpus, request: &RouteRequest) -> Result<RouteResult, CliError> {
    let mut guideline_reasons: HashMap<String, Vec<String>> = HashMap::new();
    let mut topic_reasons: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(task) = &request.task {
        for TaskMatch {
            guideline,
            provenance: MatchProvenance { words, .. },
        } in task_matches(corpus, task)
        {
            let reason = format!("task text matches: {}", words.join(" "));
            add_reason(&mut guideline_reasons, guideline.id.as_str(), &reason);
        }
    }

    let scanned = scan::scan(&request.files, request.repo.as_deref())?;

    apply_signals(
        corpus,
        scanned.signals,
        request.expand,
        &mut guideline_reasons,
        &mut topic_reasons,
    );
    let (selected, baseline) = build_entries(corpus, &guideline_reasons);
    let topics = build_topics(corpus, &topic_reasons);
    let task_only = request.task.is_some() && request.files.is_empty() && request.repo.is_none();
    Ok(RouteResult {
        selected,
        topics,
        baseline,
        truncated_rs_files: scanned.truncated_rs_files,
        warnings: scanned.warnings,
        task_only,
    })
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
    detected: SignalSet,
    expand: bool,
    guideline_reasons: &mut HashMap<String, Vec<String>>,
    topic_reasons: &mut HashMap<String, Vec<String>>,
) {
    for rule in RULES {
        if !detected.contains(rule.signal) {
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
                            add_reason(topic_reasons, section.slug(), rule.reason);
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
        let Some(entry_reasons) = reasons.get(slug) else {
            continue;
        };
        if entry_reasons.is_empty() {
            continue;
        }
        topics.push((
            order,
            RouteTopic {
                slug: slug.to_owned(),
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

/// Order selected entries and collect universal baseline entries.
fn build_entries(
    corpus: &Corpus,
    reasons: &HashMap<String, Vec<String>>,
) -> (Vec<RouteEntry>, Vec<RouteBaseline>) {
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
                section: corpus.section_slug(&guideline.section).to_owned(),
                reasons: entry_reasons.clone(),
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

    let selected = selected
        .into_iter()
        .map(|(_, entry)| entry)
        .collect::<Vec<_>>();
    let mut baseline = Vec::new();
    if let Some(section) = corpus.section_by_slug("universal-guidelines") {
        let slug = section.slug();
        for guideline in &section.guidelines {
            baseline.push(RouteBaseline {
                id: guideline.id.as_str().to_owned(),
                title: guideline.title.clone(),
                why: guideline.why.clone(),
                section: slug.to_owned(),
            });
        }
    }
    (selected, baseline)
}

#[cfg(test)]
mod tests {
    use super::{RouteBaseline, RouteEntry, RouteRequest, RouteResult, RouteTopic, route, scan};
    use crate::corpus::corpus;

    fn empty_result(
        warnings: Vec<String>,
        truncated_rs_files: bool,
        task_only: bool,
    ) -> RouteResult {
        RouteResult {
            selected: Vec::new(),
            topics: Vec::new(),
            baseline: Vec::new(),
            truncated_rs_files,
            warnings,
            task_only,
        }
    }

    #[test]
    fn diagnostics_include_warnings_cap_note_and_task_only_note_in_order() {
        let result = empty_result(vec!["w1".to_owned(), "w2".to_owned()], true, true);
        assert_eq!(
            result.diagnostics(),
            vec![
                "w1".to_owned(),
                "w2".to_owned(),
                format!(
                    "stopped scanning .rs files after {} files",
                    scan::MAX_RS_FILES
                ),
                "no guidelines match the task".to_owned(),
            ]
        );
        assert_eq!(
            empty_result(Vec::new(), false, false).diagnostics(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn diagnostics_omit_task_note_when_selected_or_topics_present() {
        let mut with_selected = empty_result(Vec::new(), false, true);
        with_selected.selected.push(RouteEntry {
            id: "M-UNSAFE".to_owned(),
            title: "Unsafe".to_owned(),
            why: "Why".to_owned(),
            section: "universal-guidelines".to_owned(),
            reasons: Vec::new(),
        });
        assert_eq!(with_selected.diagnostics(), Vec::<String>::new());

        let mut with_topics = empty_result(Vec::new(), false, true);
        with_topics.topics.push(RouteTopic {
            slug: "unsafe".to_owned(),
            title: "Unsafe".to_owned(),
            count: 1,
            reasons: Vec::new(),
        });
        assert_eq!(with_topics.diagnostics(), Vec::<String>::new());
    }

    #[test]
    fn route_sets_task_only_for_task_no_match_only() {
        let no_match = route(
            corpus(),
            &RouteRequest::new(Some("add a CLI flag".to_owned()), Vec::new(), None),
        )
        .expect("task routing succeeds");
        assert_eq!(
            no_match.diagnostics(),
            vec!["no guidelines match the task".to_owned()]
        );

        let matched = route(
            corpus(),
            &RouteRequest::new(Some("unsafe".to_owned()), Vec::new(), None),
        )
        .expect("task routing succeeds");
        assert_eq!(matched.diagnostics(), Vec::<String>::new());
    }

    #[test]
    fn route_result_json_omits_diagnostics_and_keeps_shape() {
        let result = RouteResult {
            selected: Vec::new(),
            topics: Vec::new(),
            baseline: vec![RouteBaseline {
                id: "M-DOCUMENTED-MAGIC".to_owned(),
                title: "Documented magic".to_owned(),
                why: "Why".to_owned(),
                section: "universal-guidelines".to_owned(),
            }],
            truncated_rs_files: true,
            warnings: vec!["warn".to_owned()],
            task_only: true,
        };
        let value = serde_json::to_value(&result).expect("route result serializes");
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("route result is an object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["baseline", "selected", "topics"]);
    }
}
