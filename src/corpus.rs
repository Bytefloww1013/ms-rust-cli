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
///
/// Values always match `M-[A-Z0-9]+(-[A-Z0-9]+)*`. Construct one with
/// [`GuidelineId::parse`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct GuidelineId(String);

impl GuidelineId {
    /// Parse an id, normalizing case and adding the `M-` prefix when missing.
    ///
    /// Returns `None` unless the normalized id matches `M-[A-Z0-9]+(-[A-Z0-9]+)*`.
    /// Input such as `m-app-error` or `app-error` becomes `M-APP-ERROR`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ms_rust_cli::corpus::GuidelineId;
    ///
    /// let id = GuidelineId::parse("app-error").expect("valid id");
    /// assert_eq!(id.as_str(), "M-APP-ERROR");
    /// assert!(GuidelineId::parse("M-").is_none());
    /// assert!(GuidelineId::parse("foo bar").is_none());
    /// ```
    pub fn parse(raw: impl AsRef<str>) -> Option<Self> {
        let upper = raw.as_ref().trim().to_ascii_uppercase();
        let normalized = if upper.starts_with("M-") {
            upper
        } else {
            format!("M-{upper}")
        };
        is_anchor(&normalized).then_some(Self(normalized))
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
    /// Canonical slug computed from the title at parse time.
    #[serde(skip)]
    slug: String,
}

impl Section {
    /// Return the stored lowercase hyphen-separated slug.
    ///
    /// The slug is computed from the title at parse time: each run of
    /// non-alphanumeric characters becomes one hyphen, and leading or trailing
    /// hyphens are dropped. For example, `Libraries / UX Guidelines` becomes
    /// `libraries-ux-guidelines`.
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
    pub fn slug(&self) -> &str {
        &self.slug
    }

    /// Return `true` when this section's slug matches `query`.
    ///
    /// Matching ignores case, surrounding whitespace, and an optional
    /// `-guidelines` suffix. A blank query matches no section.
    pub(crate) fn slug_matches(&self, query: &str) -> bool {
        let wanted = query.trim().to_lowercase();
        if wanted.is_empty() {
            return false;
        }
        let slug = self.slug();
        slug == wanted.as_str() || strip_guidelines_suffix(slug) == Some(wanted.as_str())
    }
}

/// Convert a section title to a lowercase hyphen-separated slug.
fn slug_from_title(title: &str) -> String {
    let lower = title.to_lowercase();
    lower
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Remove one trailing `-guidelines` suffix when the remaining name is not empty.
fn strip_guidelines_suffix(name: &str) -> Option<&str> {
    name.strip_suffix("-guidelines")
        .filter(|stripped| !stripped.is_empty())
}

/// Maximum number of nearby names shown in a not-found error.
///
/// Five keeps stderr concise for agents and humans while still covering common
/// typos and close section names.
const MAX_SUGGESTIONS: usize = 5;

/// Quality tier for a suggestion candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatchKind {
    /// The candidate starts with the query.
    Prefix,
    /// The candidate contains the query as a substring.
    Substring,
    /// The candidate is only near the query by edit distance.
    Distance,
}

/// Ranked candidate name for suggestion lookup.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    match_kind: MatchKind,
    distance: usize,
    name: String,
}

/// Return the name plus its form without a trailing `-guidelines` suffix.
fn name_forms(name: &str) -> impl Iterator<Item = &str> {
    std::iter::once(name).chain(strip_guidelines_suffix(name))
}

/// Find the best match kind and edit distance across query and name forms.
fn best_match(wanted: &str, candidate: &str) -> (MatchKind, usize) {
    let mut best = (MatchKind::Distance, usize::MAX);
    for wanted in name_forms(wanted) {
        for candidate in name_forms(candidate) {
            let distance = edit_distance(wanted, candidate);
            let kind = if !wanted.is_empty() && candidate.starts_with(wanted) {
                MatchKind::Prefix
            } else if !wanted.is_empty() && candidate.contains(wanted) {
                MatchKind::Substring
            } else {
                MatchKind::Distance
            };
            if (kind, distance) < best {
                best = (kind, distance);
            }
        }
    }
    best
}

/// Compute the Levenshtein distance between two strings.
fn edit_distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (left_index, left_char) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_char) in right.iter().enumerate() {
            let substitution = usize::from(left_char != right_char);
            current[right_index + 1] = (current[right_index] + 1)
                .min(previous[right_index + 1] + 1)
                .min(previous[right_index] + substitution);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

/// Rank names by match kind, edit distance, then name.
fn rank_names(names: impl Iterator<Item = String>, query: &str) -> Vec<String> {
    let wanted = query.trim().to_lowercase();
    let mut candidates: Vec<Candidate> = names
        .map(|name| {
            let lower = name.to_lowercase();
            let (match_kind, distance) = best_match(&wanted, &lower);
            Candidate {
                match_kind,
                distance,
                name,
            }
        })
        .collect();
    candidates.sort();
    candidates.truncate(MAX_SUGGESTIONS);
    candidates.into_iter().map(|item| item.name).collect()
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
    /// Text before the first section separator is the preamble. The document
    /// title is a level-1 heading (`# Title`) before that separator; it is not
    /// a section. Outside fenced code blocks, a line that is exactly `---` is
    /// a separator only when the next non-blank line is a level-1 heading or
    /// when no next non-blank line exists. Any other `---` line is body text.
    /// A level-1 heading after the first separator starts a section. Headings
    /// inside fenced code blocks are ignored, and a section with no guideline
    /// headings is kept with an empty guideline list. When two headings use
    /// the same guideline id, the first definition wins for lookup while both
    /// records remain in the section list.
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
    pub fn parse(text: impl AsRef<str>) -> Self {
        let lines: Vec<&str> = text.as_ref().lines().collect();
        let mut sections = Vec::new();
        let mut index = HashMap::new();

        for (title, block) in split_sections(&lines) {
            let section = parse_section(&title, &block);
            let section_idx = sections.len();
            for (guideline_idx, guideline) in section.guidelines.iter().enumerate() {
                index
                    .entry(guideline.id.clone())
                    .or_insert((section_idx, guideline_idx));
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

    /// Find a section by its slug, ignoring case and an optional `-guidelines` suffix.
    #[must_use]
    pub(crate) fn section_by_slug(&self, query: &str) -> Option<&Section> {
        self.sections
            .iter()
            .find(|section| section.slug_matches(query))
    }

    /// Return the slug of the section titled `title`.
    ///
    /// # Panics
    ///
    /// Panics when no section has that title. Guideline section titles always
    /// come from the parsed corpus.
    #[must_use]
    pub(crate) fn section_slug(&self, title: &str) -> &str {
        self.sections
            .iter()
            .find(|section| section.title == title)
            .map(Section::slug)
            .expect("guideline section exists in corpus")
    }

    /// Look up a guideline by id, ignoring case and the `M-` prefix.
    ///
    /// Returns `None` when no guideline has that id or when the id is
    /// malformed.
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
    pub fn guideline(&self, id: impl AsRef<str>) -> Option<&Guideline> {
        let key = GuidelineId::parse(id)?;
        let &(section_idx, guideline_idx) = self.index.get(&key)?;
        Some(&self.sections[section_idx].guidelines[guideline_idx])
    }

    /// Return up to five nearest guideline ids and section slugs for `query`.
    pub(crate) fn suggestions(&self, query: &str) -> Vec<String> {
        rank_names(
            self.guidelines()
                .map(|guideline| guideline.id.as_str().to_owned())
                .chain(
                    self.sections()
                        .iter()
                        .map(|section| section.slug().to_owned()),
                ),
            query,
        )
    }

    /// Return up to five nearest section slugs for `query`.
    pub(crate) fn topic_suggestions(&self, query: &str) -> Vec<String> {
        rank_names(
            self.sections()
                .iter()
                .map(|section| section.slug().to_owned()),
            query,
        )
    }
}

/// A code fence delimiter in progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fence {
    marker: char,
    length: usize,
    blockquote_depth: usize,
}

/// Tracks an open Markdown code fence across lines.
#[derive(Debug, Default)]
struct FenceState {
    open: Option<Fence>,
}

impl FenceState {
    /// Update the fence state for `line`.
    ///
    /// Returns `true` when the line starts or closes a fence or belongs to
    /// the fenced block. Leaving the blockquote that contains an open fence
    /// closes that fence, and the line is then handled as unfenced.
    fn is_fenced(&mut self, line: &str) -> bool {
        let prefix = blockquote_prefix(line);
        if let Some(open) = self.open {
            if prefix.0 >= open.blockquote_depth {
                if closes_fence(&open, prefix) {
                    self.open = None;
                }
                return true;
            }
            self.open = None;
        }
        if let Some(open) = opening_fence(prefix) {
            self.open = Some(open);
            return true;
        }
        false
    }
}

/// Strip blockquote `>` markers from `line`.
///
/// Allows 0 to 3 leading ASCII spaces before each marker and before the
/// remaining text, and consumes one optional ASCII space after each `>`.
/// Returns the blockquote nesting depth and remaining text, or `None` when
/// 4 or more spaces indent a marker or the remaining text.
fn blockquote_prefix(line: &str) -> (usize, Option<&str>) {
    let mut rest = line;
    let mut depth = 0;
    loop {
        let indent = rest.bytes().take_while(|&byte| byte == b' ').count();
        if indent > 3 {
            return (depth, None);
        }
        let after = &rest[indent..];
        if let Some(content) = after.strip_prefix('>') {
            depth += 1;
            rest = content.strip_prefix(' ').unwrap_or(content);
        } else {
            return (depth, Some(after));
        }
    }
}

/// Parse a Markdown code fence delimiter from a blockquote prefix.
///
/// Returns the marker character, marker length, text after the marker, and
/// blockquote nesting depth.
fn fence_marker((depth, rest): (usize, Option<&str>)) -> Option<(char, usize, &str, usize)> {
    let rest = rest?;
    let marker = rest.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let length = rest.chars().take_while(|&ch| ch == marker).count();
    if length < 3 {
        return None;
    }
    Some((marker, length, &rest[length..], depth))
}

/// Parse a Markdown opening code fence delimiter from a blockquote prefix.
fn opening_fence(prefix: (usize, Option<&str>)) -> Option<Fence> {
    let (marker, length, info, blockquote_depth) = fence_marker(prefix)?;
    if marker == '`' && info.contains('`') {
        return None;
    }
    Some(Fence {
        marker,
        length,
        blockquote_depth,
    })
}

/// Return true when the blockquote prefix closes the open fence.
fn closes_fence(open: &Fence, prefix: (usize, Option<&str>)) -> bool {
    matches!(
        fence_marker(prefix),
        Some((marker, length, trailing, depth))
            if marker == open.marker
                && length >= open.length
                && trailing.trim().is_empty()
                && depth == open.blockquote_depth
    )
}

/// Return true when `lines[index]` is a `---` line that separates sections.
///
/// A separator is followed by a level-1 heading or ends the text.
fn is_separator(lines: &[&str], index: usize) -> bool {
    if lines[index] != "---" {
        return false;
    }
    match lines[index + 1..]
        .iter()
        .find(|line| !line.trim().is_empty())
    {
        Some(line) => line.starts_with("# "),
        None => true,
    }
}

/// Split the raw text into section titles and their line blocks.
fn split_sections<'a>(lines: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut sections = Vec::new();
    let mut current: Option<(String, Vec<&'a str>)> = None;
    let mut fence = FenceState::default();
    let mut preamble = true;

    for (index, &line) in lines.iter().enumerate() {
        if fence.is_fenced(line) {
            if let Some((_, block)) = current.as_mut() {
                block.push(line);
            }
            continue;
        }
        if is_separator(lines, index) {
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
    let mut fence = FenceState::default();

    for (idx, &line) in lines.iter().enumerate() {
        if fence.is_fenced(line) {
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
        slug: slug_from_title(title),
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
    rest.split('-').all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit())
    })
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
    let end = body_lines
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .map_or(0, |last| last + 1);
    let body = body_lines[..end].join("\n");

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

#[cfg(test)]
mod tests {
    use super::{Corpus, FenceState, MAX_SUGGESTIONS, corpus};

    #[test]
    fn fence_state_accepts_four_spaces_after_blockquote_marker() {
        let mut fence = FenceState::default();
        assert!(fence.is_fenced(">    > ```rust"));
        assert!(fence.is_fenced(">    > let value = 1;"));
        assert!(fence.is_fenced(">    > ```"));
        assert!(!fence.is_fenced(">    > after"));
        assert!(!fence.is_fenced("## After (M-AFTER) { #M-AFTER }"));
        assert!(!fence.is_fenced(">     > ```rust"));
    }

    #[test]
    fn suggestions_rank_prefix_matches_before_fuzzy_ids() {
        let ranked = corpus().suggestions("libraries");
        assert_eq!(
            ranked,
            [
                "libraries-ux-guidelines",
                "libraries-building-guidelines",
                "libraries-resilience-guidelines",
                "libraries-interoperability-guidelines",
                "library-guidelines",
            ]
        );
    }

    #[test]
    fn suggestions_compare_topic_slugs_without_guidelines_suffix() {
        let ranked = corpus().suggestions("safety-guidelines");
        assert_eq!(ranked.first().map(String::as_str), Some("safety"));
        assert_eq!(corpus().suggestions("  safety-guidelines  "), ranked);
    }

    #[test]
    fn suggestions_rank_substring_matches_before_fuzzy_names() {
        let ranked = corpus().suggestions("resil");
        assert_eq!(
            ranked.first().map(String::as_str),
            Some("libraries-resilience-guidelines")
        );
    }

    #[test]
    fn suggestions_keep_known_typo_rankings() {
        assert_eq!(
            corpus()
                .suggestions("M-APP-EROR")
                .first()
                .map(String::as_str),
            Some("M-APP-ERROR")
        );
        assert_eq!(
            corpus()
                .suggestions("universal-guides")
                .first()
                .map(String::as_str),
            Some("universal-guidelines")
        );
        assert!(
            corpus()
                .suggestions("M-NOPE")
                .iter()
                .any(|name| name == "M-OOBE")
        );
        assert_eq!(corpus().suggestions("M-NOPE").len(), MAX_SUGGESTIONS);
    }

    #[test]
    fn duplicate_slugs_resolve_to_first_section_in_upstream_order() {
        let parsed = Corpus::parse("---\n\n# A B Guidelines\n\n# A-B-Guidelines\n");
        assert_eq!(parsed.sections().len(), 2);
        assert_eq!(parsed.sections()[0].slug(), "a-b-guidelines");
        assert_eq!(parsed.sections()[1].slug(), "a-b-guidelines");
        assert_eq!(
            parsed
                .section_by_slug("a-b-guidelines")
                .map(|section| section.title.as_str()),
            Some("A B Guidelines")
        );
        assert_eq!(
            parsed
                .section_by_slug(" A-B ")
                .map(|section| section.title.as_str()),
            Some("A B Guidelines")
        );
    }

    #[test]
    fn section_serialization_skips_the_stored_slug() {
        let parsed = Corpus::parse("---\n\n# A B\n");
        let value = serde_json::to_value(&parsed.sections()[0]).expect("section serializes");
        let object = value.as_object().expect("section is an object");
        assert_eq!(object.len(), 2);
        assert!(object.contains_key("title"));
        assert!(object.contains_key("guidelines"));
    }
}
