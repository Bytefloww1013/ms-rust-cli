//! Rendering of command results as plain Markdown or JSON.

use serde::Serialize;

use crate::error::CliError;
use crate::route::{RouteEntry, RouteTopic};

/// One section entry returned by `msrust topics`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TopicEntry {
    /// Lowercase hyphen-separated section slug.
    pub slug: String,
    /// Section title from the guidelines text.
    pub title: String,
    /// Number of guidelines in the section.
    pub count: usize,
}

/// One guideline entry returned by `msrust list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListEntry {
    /// Normalized guideline id, such as `M-APP-ERROR`.
    pub id: String,
    /// Guideline title from the heading.
    pub title: String,
    /// Slug of the section that contains the guideline.
    pub section: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
}

/// One guideline entry returned by `msrust show`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShowEntry {
    /// Normalized guideline id, such as `M-APP-ERROR`.
    pub id: String,
    /// Guideline title from the heading.
    pub title: String,
    /// Slug of the section that contains the guideline.
    pub section: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
    /// Text inside the optional `<version>` tag.
    pub version: Option<String>,
    /// Guideline Markdown body after the metadata tags.
    pub body: String,
}

/// One guideline hit returned by `msrust search`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchEntry {
    /// Normalized guideline id, such as `M-APP-ERROR`.
    pub id: String,
    /// Guideline title from the heading.
    pub title: String,
    /// Slug of the section that contains the guideline.
    pub section: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
    /// Relevance score, higher scores first.
    pub score: f64,
    /// Guideline Markdown body when `--full` is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Text inside the optional `<version>` tag, omitted from JSON.
    #[serde(skip)]
    pub version: Option<String>,
}

/// Version and embedded guidelines metadata returned by `msrust info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InfoEntry {
    /// Version of the `msrust` binary.
    pub version: String,
    /// SHA-256 digest of the embedded guidelines text.
    pub guidelines_sha256: String,
    /// Upstream generation date from the guidelines text.
    pub guidelines_date: String,
}

/// A command result rendered as Markdown text or one JSON document.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Sections listed by `msrust topics`.
    Topics(Vec<TopicEntry>),
    /// Guideline summaries listed by `msrust list`.
    List(Vec<ListEntry>),
    /// Full guidelines printed by `msrust show`.
    Show(Vec<ShowEntry>),
    /// Ranked search hits printed by `msrust search`.
    Search(Vec<SearchEntry>),
    /// Agent instructions printed by `msrust agents`.
    Agents(String),
    /// Confirmation that `msrust agents --write` updated a file.
    Written(String),
    /// Metadata printed by `msrust info`.
    Info(InfoEntry),
    /// License text printed by `msrust info --license`.
    License(String),
    /// Ordered guidelines and topics selected by `msrust route`.
    Route {
        /// Selected guideline entries followed by baseline entries.
        entries: Vec<RouteEntry>,
        /// Selected topic entries from section-level rules.
        topics: Vec<RouteTopic>,
    },
}

impl Output {
    /// Render the command result as Markdown text or one JSON document.
    ///
    /// JSON output is one pretty-printed JSON value (an array, object, or
    /// string depending on the variant). Text output is plain Markdown, or the
    /// license text for `Output::License`, with no color codes.
    ///
    /// # Errors
    ///
    /// Returns an error when the result cannot be serialized as JSON.
    ///
    /// # Examples
    ///
    /// ```
    /// use ms_rust_cli::output::Output;
    ///
    /// let output = Output::List(Vec::new());
    /// assert_eq!(output.render(true).expect("JSON renders"), "[]");
    /// assert_eq!(output.render(false).expect("text renders"), "");
    /// ```
    pub fn render(&self, json: bool) -> Result<String, CliError> {
        if json {
            let rendered = match self {
                Self::Topics(entries) => serde_json::to_string_pretty(entries)?,
                Self::List(entries) => serde_json::to_string_pretty(entries)?,
                Self::Show(entries) => serde_json::to_string_pretty(entries)?,
                Self::Search(entries) => serde_json::to_string_pretty(entries)?,
                Self::Agents(block) => serde_json::to_string_pretty(block)?,
                Self::Written(path) => {
                    serde_json::to_string_pretty(&serde_json::json!({ "written": path }))?
                }
                Self::Info(entry) => serde_json::to_string_pretty(entry)?,
                Self::License(text) => serde_json::to_string_pretty(text)?,
                Self::Route { entries, topics } => {
                    serde_json::to_string_pretty(&route_json(entries, topics))?
                }
            };
            Ok(rendered)
        } else {
            Ok(match self {
                Self::Topics(entries) => render_topics(entries),
                Self::List(entries) => render_list(entries),
                Self::Show(entries) => render_show(entries),
                Self::Search(entries) => render_search(entries),
                Self::Agents(block) => block.clone(),
                Self::Written(path) => format!("Wrote agent instructions to {path}"),
                Self::Info(entry) => render_info(entry),
                Self::License(text) => text.clone(),
                Self::Route { entries, topics } => render_route(entries, topics),
            })
        }
    }
}

#[derive(Serialize)]
struct RouteJson<'a> {
    selected: Vec<RouteSelectedJson<'a>>,
    topics: Vec<RouteTopicJson<'a>>,
    baseline: Vec<RouteBaselineJson<'a>>,
}

#[derive(Serialize)]
struct RouteSelectedJson<'a> {
    id: &'a str,
    title: &'a str,
    why: &'a str,
    section: &'a str,
    reasons: &'a [String],
}

#[derive(Serialize)]
struct RouteTopicJson<'a> {
    slug: &'a str,
    title: &'a str,
    count: usize,
    reasons: &'a [String],
}

#[derive(Serialize)]
struct RouteBaselineJson<'a> {
    id: &'a str,
    title: &'a str,
    why: &'a str,
    section: &'a str,
}

fn route_json<'a>(entries: &'a [RouteEntry], topics: &'a [RouteTopic]) -> RouteJson<'a> {
    let mut selected = Vec::new();
    let mut baseline = Vec::new();
    for entry in entries {
        if entry.baseline {
            baseline.push(RouteBaselineJson {
                id: &entry.id,
                title: &entry.title,
                why: &entry.why,
                section: &entry.section,
            });
        } else {
            selected.push(RouteSelectedJson {
                id: &entry.id,
                title: &entry.title,
                why: &entry.why,
                section: &entry.section,
                reasons: &entry.reasons,
            });
        }
    }
    let topics = topics
        .iter()
        .map(|topic| RouteTopicJson {
            slug: &topic.slug,
            title: &topic.title,
            count: topic.count,
            reasons: &topic.reasons,
        })
        .collect();
    RouteJson {
        selected,
        topics,
        baseline,
    }
}

fn render_route(entries: &[RouteEntry], topics: &[RouteTopic]) -> String {
    let selected = entries
        .iter()
        .filter(|entry| !entry.baseline)
        .collect::<Vec<_>>();
    let baseline = entries
        .iter()
        .filter(|entry| entry.baseline)
        .collect::<Vec<_>>();

    let mut sections = Vec::new();
    if !selected.is_empty() {
        let mut lines = Vec::new();
        for entry in selected {
            lines.push(format!("- `{}` {}: {}", entry.id, entry.title, entry.why));
            for reason in &entry.reasons {
                lines.push(format!("  - {reason}"));
            }
        }
        sections.push(format!("## Selected guidelines\n\n{}", lines.join("\n")));
    }

    if !topics.is_empty() {
        let mut lines = Vec::new();
        for topic in topics {
            let noun = guideline_noun(topic.count);
            lines.push(format!(
                "- `{}`: {} ({} {noun})",
                topic.slug, topic.title, topic.count
            ));
            for reason in &topic.reasons {
                lines.push(format!("  - {reason}"));
            }
        }
        sections.push(format!("## Selected topics\n\n{}", lines.join("\n")));
    }

    if !baseline.is_empty() {
        let lines = baseline
            .iter()
            .map(|entry| format!("- `{}` {}", entry.id, entry.title))
            .collect::<Vec<_>>();
        sections.push(format!("## Baseline\n\n{}", lines.join("\n")));
    }

    sections.push(String::from(
        "Run `msrust show <ID>` to read a guideline in full, or `msrust list --topic <slug>` (or `msrust show <slug>`) for a topic.",
    ));
    sections.join("\n\n")
}

fn guideline_noun(count: usize) -> &'static str {
    if count == 1 {
        "guideline"
    } else {
        "guidelines"
    }
}

fn render_info(entry: &InfoEntry) -> String {
    format!(
        "- `msrust` version: `{}`\n- Guidelines SHA-256: `{}`\n- Guidelines date: `{}`",
        entry.version, entry.guidelines_sha256, entry.guidelines_date
    )
}

fn render_topics(entries: &[TopicEntry]) -> String {
    let mut lines = Vec::with_capacity(entries.len());
    for entry in entries {
        let noun = guideline_noun(entry.count);
        lines.push(format!(
            "- `{}`: {} ({} {noun})",
            entry.slug, entry.title, entry.count
        ));
    }
    lines.join("\n")
}

fn render_list(entries: &[ListEntry]) -> String {
    entries
        .iter()
        .map(|entry| format!("- `{}` {}: {}", entry.id, entry.title, entry.why))
        .collect::<Vec<_>>()
        .join("\n")
}

fn render_show(entries: &[ShowEntry]) -> String {
    entries
        .iter()
        .map(render_show_entry)
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn render_show_entry(entry: &ShowEntry) -> String {
    let mut rendered = format!(
        "## {} ({}) {{ #{} }}\n\n<why>{}</why>",
        entry.title, entry.id, entry.id, entry.why
    );
    if let Some(version) = &entry.version {
        rendered.push_str("\n\n<version>");
        rendered.push_str(version);
        rendered.push_str("</version>");
    }
    if !entry.body.is_empty() {
        rendered.push_str("\n\n");
        rendered.push_str(&entry.body);
    }
    rendered
}

fn render_search(entries: &[SearchEntry]) -> String {
    let separator = if entries.first().is_some_and(|entry| entry.body.is_some()) {
        "\n\n"
    } else {
        "\n"
    };
    entries
        .iter()
        .map(render_search_entry)
        .collect::<Vec<_>>()
        .join(separator)
}

fn render_search_entry(entry: &SearchEntry) -> String {
    let line = format!(
        "- `{}` {}: {} ({})",
        entry.id, entry.title, entry.why, entry.section
    );
    let Some(body) = &entry.body else {
        return line;
    };
    let show = ShowEntry {
        id: entry.id.clone(),
        title: entry.title.clone(),
        section: entry.section.clone(),
        why: entry.why.clone(),
        version: entry.version.clone(),
        body: body.clone(),
    };
    format!("{line}\n\n{}", render_show_entry(&show))
}
