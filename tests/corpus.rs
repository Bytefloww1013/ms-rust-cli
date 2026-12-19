use std::collections::HashSet;
use std::io::Write;
use std::process::{Command, Stdio};

use ms_rust_cli::corpus::{Corpus, GUIDELINES_TEXT, corpus};

#[test]
fn parsed_ids_match_every_raw_anchor_once() {
    let mut expected = HashSet::new();
    for (pos, _) in GUIDELINES_TEXT.match_indices("{ #M-") {
        let rest = &GUIDELINES_TEXT[pos + "{ #".len()..];
        let end = rest.find([' ', '}', '\n']).unwrap_or(rest.len());
        expected.insert(rest[..end].to_owned());
    }

    let ids: Vec<&str> = corpus().guidelines().map(|g| g.id.as_str()).collect();
    let unique: HashSet<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    assert_eq!(ids.len(), unique.len(), "parsed duplicate guideline ids");
    assert_eq!(unique, expected);
}

#[test]
fn every_guideline_has_title_section_and_body() {
    for guideline in corpus().guidelines() {
        assert!(
            !guideline.title.trim().is_empty(),
            "{} has an empty title",
            guideline.id
        );
        assert!(
            !guideline.section.trim().is_empty(),
            "{} has an empty section",
            guideline.id
        );
        assert!(
            !guideline.why.trim().is_empty(),
            "{} has an empty why",
            guideline.id
        );
        assert!(
            !guideline.body.trim().is_empty(),
            "{} has an empty body",
            guideline.id
        );
    }
}

#[test]
fn embedded_text_matches_sha256_file() {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("failed to start sha256sum");
    child
        .stdin
        .take()
        .expect("sha256sum stdin")
        .write_all(GUIDELINES_TEXT.as_bytes())
        .expect("write guidelines to sha256sum");
    let output = child.wait_with_output().expect("wait for sha256sum");
    assert!(output.status.success(), "sha256sum failed");
    let computed = String::from_utf8(output.stdout)
        .expect("sha256sum output is utf-8")
        .split_whitespace()
        .next()
        .expect("sha256 digest")
        .to_owned();
    let expected = include_str!("../guidelines/all.txt.sha256").trim();
    assert_eq!(computed, expected);
}

#[test]
fn lookup_accepts_case_and_optional_prefix() {
    let by_upper = corpus().guideline("M-APP-ERROR").expect("M-APP-ERROR");
    let by_lower = corpus().guideline("m-app-error").expect("m-app-error");
    let by_bare = corpus().guideline("app-error").expect("app-error");
    assert_eq!(by_upper.id.as_str(), "M-APP-ERROR");
    assert_eq!(by_upper, by_lower);
    assert_eq!(by_upper, by_bare);
    assert_eq!(by_upper.why, "simple application-level error handling.");
}

#[test]
fn sections_keep_upstream_order_and_keep_empty_sections() {
    let parsed = corpus();
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, raw_section_titles(GUIDELINES_TEXT));

    for empty_title in ["Library Guidelines", "Safety"] {
        let section = parsed
            .sections()
            .iter()
            .find(|section| section.title == empty_title)
            .unwrap_or_else(|| panic!("{empty_title} section is missing"));
        assert!(
            section.guidelines.is_empty(),
            "{empty_title} should have no guidelines"
        );
    }
}

#[test]
fn section_slugs_follow_the_title_rule() {
    let section = corpus()
        .sections()
        .iter()
        .find(|section| section.title == "Libraries / UX Guidelines")
        .expect("UX section");
    assert_eq!(section.slug(), "libraries-ux-guidelines");

    let synthetic = Corpus::parse("---\n\n# A -- B!!\n");
    assert_eq!(synthetic.sections()[0].slug(), "a-b");
}

#[test]
fn parser_ignores_headings_in_fenced_code_blocks() {
    let text = "# Pragmatic Rust Guidelines\n\n---\n\n# Test Section\n\n\
        ## First rule (M-FIRST) { #M-FIRST }\n\n<why>first reason</why>\n\n\
        Body before.\n\n```rust\n# not a heading\n\
        ## Not a guideline (M-FAKE) { #M-FAKE }\n```\n\nBody after.\n";
    let parsed = Corpus::parse(text);
    assert_eq!(parsed.sections().len(), 1);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST"]);
    let rule = parsed.guideline("M-FIRST").expect("rule exists");
    assert!(rule.body.contains("# not a heading"));
    assert!(
        rule.body
            .contains("## Not a guideline (M-FAKE) { #M-FAKE }")
    );
    assert!(rule.body.contains("Body after."));
    assert!(parsed.guideline("M-FAKE").is_none());
}

#[test]
fn parser_reads_optional_version_tag() {
    let versioned = "---\n\n# Test Section\n\n\
        ## First rule (M-FIRST) { #M-FIRST }\n\n<why>first reason</why>\n\n\
        <version>2026-11</version>\n\nVersioned body.\n";
    let parsed = Corpus::parse(versioned);
    let rule = parsed.guideline("M-FIRST").expect("rule exists");
    assert_eq!(rule.why, "first reason");
    assert_eq!(rule.version.as_deref(), Some("2026-11"));
    assert_eq!(rule.body, "Versioned body.");

    let plain = "---\n\n# Test Section\n\n\
        ## Rule (M-PLAIN) { #M-PLAIN }\n\n<why>reason</why>\n\nPlain body.\n";
    let parsed = Corpus::parse(plain);
    let rule = parsed.guideline("M-PLAIN").expect("plain rule exists");
    assert!(rule.version.is_none());
    assert_eq!(rule.body, "Plain body.");
}

fn raw_section_titles(text: &str) -> Vec<String> {
    let mut titles = Vec::new();
    let mut in_fence = false;
    let mut skipped_doc_title = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some(title) = line.strip_prefix("# ") {
            if skipped_doc_title {
                titles.push(title.trim().to_owned());
            } else {
                skipped_doc_title = true;
            }
        }
    }
    titles
}
