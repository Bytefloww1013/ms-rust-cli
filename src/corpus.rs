//! Embedded Microsoft Pragmatic Rust Guidelines corpus.
//!
//! The module embeds `guidelines/all.txt` in the binary, parses it into
//! [`Section`] and [`Guideline`] records once per process, and exposes lookup
//! by guideline id. No network access or external file read happens at run
//! time.

use std::collections::HashMap;
use std::fmt;
use std::sync::LazyLock;

use serde::Serialize;

/// The vendored Pragmatic Rust Guidelines text.
pub const GUIDELINES_TEXT: &str = include_str!("../guidelines/all.txt");

static CORPUS: LazyLock<Corpus> = LazyLock::new(|| Corpus::parse(GUIDELINES_TEXT));

/// Return the embedded corpus, parsed once per process.
#[must_use]
pub fn corpus() -> &'static Corpus {
    &CORPUS
}

/// Canonical identifier for a guideline, such as `M-APP-ERROR`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct GuidelineId(String);

impl GuidelineId {
    /// Normalize an id to uppercase and add the `M-` prefix when missing.
    ///
    /// Input such as `m-app-error` or `app-error` becomes `M-APP-ERROR`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ms_rust_cli::corpus::GuidelineId;
    ///
    /// assert_eq!(GuidelineId::new("app-error").as_str(), "M-APP-ERROR");
    /// assert_eq!(GuidelineId::new("M-APP-ERROR").as_str(), "M-APP-ERROR");
    /// ```
    #[must_use]
    pub fn new(raw: &str) -> Self {
        let upper = raw.trim().to_ascii_uppercase();
        if upper.starts_with("M-") {
            Self(upper)
        } else {
            Self(format!("M-{upper}"))
        }
    }

    /// Return the normalized id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for GuidelineId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One parsed Pragmatic Rust Guideline record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Guideline {
    /// Normalized `M-` identifier from the heading anchor.
    pub id: GuidelineId,
    /// Heading text with the id suffix removed.
    pub title: String,
    /// Title of the section that contains this guideline.
    pub section: String,
    /// Text inside the guideline's `<why>` tag.
    pub why: String,
    /// Text inside an optional `<version>` tag.
    pub version: Option<String>,
    /// Guideline Markdown body after the metadata tags.
    pub body: String,
}

/// One top-level guideline section in upstream order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    /// Section heading without the leading `# `.
    pub title: String,
    /// Guidelines in upstream order.
    pub guidelines: Vec<Guideline>,
}

impl Section {
    /// Convert the title to a lowercase hyphen-separated slug.
    ///
    /// Each run of non-alphanumeric characters becomes one hyphen, and leading
    /// or trailing hyphens are dropped. For example, `Libraries / UX Guidelines`
    /// becomes `libraries-ux-guidelines`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ms_rust_cli::corpus::corpus;
    ///
    /// let section = corpus()
    ///     .sections()
    ///     .iter()
    ///     .find(|section| section.title == "Libraries / UX Guidelines")
    ///     .expect("UX section exists");
    /// assert_eq!(section.slug(), "libraries-ux-guidelines");
    /// ```
    #[must_use]
    pub fn slug(&self) -> String {
        let lower = self.title.to_lowercase();
        lower
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-")
    }
}

/// Parsed guidelines organized into sections with lookup by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Corpus {
    /// Sections in upstream order.
    sections: Vec<Section>,
    /// Maps each normalized id to its section and guideline index.
    #[serde(skip)]
    index: HashMap<GuidelineId, (usize, usize)>,
}

impl Corpus {
    /// Parse the combined guidelines text into sections and records.
    ///
    /// Headings inside fenced code blocks are ignored. A section with no
    /// guideline headings is kept with an empty guideline list.
    ///
    /// # Examples
    ///
    /// ```
    /// use ms_rust_cli::corpus::Corpus;
    ///
    /// let text = "---\n\n# Example\n\n## Rule (M-RULE) { #M-RULE }\n\n\
    ///     <why>reason</why>\n\nBody.\n";
    /// let corpus = Corpus::parse(text);
    /// assert_eq!(corpus.sections().len(), 1);
    /// assert!(corpus.guideline("rule").is_some());
    /// ```
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let lines: Vec<&str> = text.lines().collect();
        let mut sections = Vec::new();
        let mut index = HashMap::new();

        for (title, block) in split_sections(&lines) {
            let section = parse_section(&title, &block);
            let section_idx = sections.len();
            for (guideline_idx, guideline) in section.guidelines.iter().enumerate() {
                index.insert(guideline.id.clone(), (section_idx, guideline_idx));
            }
            sections.push(section);
        }

        Self { sections, index }
    }

    /// Return all sections in upstream order.
    #[must_use]
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Iterate over every guideline in upstream order.
    pub fn guidelines(&self) -> impl Iterator<Item = &Guideline> {
        self.sections
            .iter()
            .flat_map(|section| section.guidelines.iter())
    }

    /// Look up a guideline by id, ignoring case and the `M-` prefix.
    ///
    /// # Examples
    ///
    /// ```
    /// use ms_rust_cli::corpus::corpus;
    ///
    /// let guideline = corpus().guideline("app-error").expect("known guideline");
    /// assert_eq!(guideline.id.as_str(), "M-APP-ERROR");
    /// ```
    #[must_use]
    pub fn guideline(&self, id: &str) -> Option<&Guideline> {
        let key = GuidelineId::new(id);
        let &(section_idx, guideline_idx) = self.index.get(&key)?;
        Some(&self.sections[section_idx].guidelines[guideline_idx])
    }
}

/// A code fence delimiter in progress.
struct Fence {
    marker: char,
    length: usize,
}

/// Parse a Markdown code fence delimiter, including one inside a blockquote.
fn fence_marker(line: &str) -> Option<(char, usize, bool)> {
    let mut rest = line.trim();
    while let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    let marker = rest.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let length = rest.chars().take_while(|&ch| ch == marker).count();
    if length < 3 {
        return None;
    }
    let trailing = rest[length..].trim().is_empty();
    Some((marker, length, trailing))
}

/// Return true when `line` closes the open fence.
fn closes_fence(open: &Fence, line: &str) -> bool {
    matches!(
        fence_marker(line),
        Some((marker, length, true)) if marker == open.marker && length >= open.length
    )
}

/// Split the raw text into section titles and their line blocks.
fn split_sections<'a>(lines: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut sections = Vec::new();
    let mut current: Option<(String, Vec<&'a str>)> = None;
    let mut fence: Option<Fence> = None;
    let mut preamble = true;

    for &line in lines {
        if let Some(open) = fence.as_ref() {
            if closes_fence(open, line) {
                fence = None;
            }
            if let Some((_, block)) = current.as_mut() {
                block.push(line);
            }
            continue;
        }
        if let Some((marker, length, _)) = fence_marker(line) {
            fence = Some(Fence { marker, length });
            if let Some((_, block)) = current.as_mut() {
                block.push(line);
            }
            continue;
        }
        if line.trim() == "---" {
            if let Some(section) = current.take() {
                sections.push(section);
            }
            preamble = false;
            continue;
        }
        if let Some(title) = line.strip_prefix("# ") {
            if !preamble {
                if let Some(section) = current.take() {
                    sections.push(section);
                }
                current = Some((title.trim().to_owned(), Vec::new()));
            }
            continue;
        }
        if preamble {
            continue;
        }
        if let Some((_, block)) = current.as_mut() {
            block.push(line);
        }
    }

    if let Some(section) = current.take() {
        sections.push(section);
    }
    sections
}

/// Parse one section block into its title and guideline records.
fn parse_section(title: &str, lines: &[&str]) -> Section {
    let mut starts: Vec<(usize, String, GuidelineId)> = Vec::new();
    let mut fence: Option<Fence> = None;

    for (idx, &line) in lines.iter().enumerate() {
        if let Some(open) = fence.as_ref() {
            if closes_fence(open, line) {
                fence = None;
            }
            continue;
        }
        if let Some((marker, length, _)) = fence_marker(line) {
            fence = Some(Fence { marker, length });
            continue;
        }
        if let Some((guideline_title, id)) = parse_heading(line) {
            starts.push((idx, guideline_title, id));
        }
    }

    let mut guidelines = Vec::with_capacity(starts.len());
    for (position, (start_idx, guideline_title, id)) in starts.iter().enumerate() {
        let end_idx = starts
            .get(position + 1)
            .map_or(lines.len(), |(next_idx, _, _)| *next_idx);
        let content = &lines[start_idx + 1..end_idx];
        guidelines.push(parse_guideline(title, guideline_title, id.clone(), content));
    }

    Section {
        title: title.to_owned(),
        guidelines,
    }
}

/// Parse a guideline heading of the form `## Title (M-ID) { #M-ID }`.
fn parse_heading(line: &str) -> Option<(String, GuidelineId)> {
    let rest = line.strip_prefix("## ")?;
    let rest = rest.strip_suffix(" }")?;
    let (title_part, anchor) = rest.rsplit_once(" { #")?;
    if !is_anchor(anchor) {
        return None;
    }
    let suffix = format!(" ({anchor})");
    let title = title_part.strip_suffix(&suffix)?.trim();
    if title.is_empty() {
        return None;
    }
    Some((title.to_owned(), GuidelineId(anchor.to_owned())))
}

/// Return true when the text is an uppercase `M-` anchor.
fn is_anchor(anchor: &str) -> bool {
    let Some(rest) = anchor.strip_prefix("M-") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '-')
}

/// Parse one guideline record from its heading identity and content lines.
fn parse_guideline(
    section_title: &str,
    title: &str,
    id: GuidelineId,
    content: &[&str],
) -> Guideline {
    let mut why = String::new();
    let mut version = None;
    let mut pos = skip_blank_lines(content, 0);

    while pos < content.len() {
        if let Some(text) = extract_tag(content[pos], "why") {
            why = text;
            pos = skip_blank_lines(content, pos + 1);
        } else if let Some(text) = extract_tag(content[pos], "version") {
            version = Some(text);
            pos = skip_blank_lines(content, pos + 1);
        } else {
            break;
        }
    }

    let body_lines = &content[pos..];
    let start = body_lines
        .iter()
        .position(|line| !line.trim().is_empty())
        .unwrap_or(body_lines.len());
    let end = body_lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(start, |last| last + 1);
    let body = body_lines[start..end].join("\n");

    Guideline {
        id,
        title: title.to_owned(),
        section: section_title.to_owned(),
        why,
        version,
        body,
    }
}

/// Advance past blank lines.
fn skip_blank_lines(lines: &[&str], mut pos: usize) -> usize {
    while pos < lines.len() && lines[pos].trim().is_empty() {
        pos += 1;
    }
    pos
}

/// Return the text inside `<tag>...</tag>` when it occupies the whole line.
fn extract_tag(line: &str, tag: &str) -> Option<String> {
    let trimmed = line.trim();
    let opening = format!("<{tag}>");
    let closing = format!("</{tag}>");
    let rest = trimmed.strip_prefix(&opening)?;
    let inner = rest.strip_suffix(&closing)?;
    Some(inner.to_owned())
}
