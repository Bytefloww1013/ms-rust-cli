use std::collections::HashSet;
use std::fmt::Write as _;

use ms_rust_cli::corpus::{Corpus, GUIDELINES_TEXT, GuidelineId, corpus};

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
    let computed = sha256_hex(GUIDELINES_TEXT.as_bytes());
    let expected = include_str!("../guidelines/all.txt.sha256").trim();
    assert_eq!(computed, expected);
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Compute the lowercase SHA-256 digest of `input` following FIPS 180-4.
fn sha256_hex(input: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut message = input.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.as_chunks::<64>().0 {
        let mut words = [0u32; 64];
        for (index, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            words[index] = u32::from_be_bytes(*word);
        }
        for index in 16..64 {
            let sigma0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let sigma1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(sigma0)
                .wrapping_add(words[index - 7])
                .wrapping_add(sigma1);
        }

        let mut work = state;
        for index in 0..64 {
            let sigma1 =
                work[4].rotate_right(6) ^ work[4].rotate_right(11) ^ work[4].rotate_right(25);
            let ch = (work[4] & work[5]) ^ (!work[4] & work[6]);
            let temp1 = work[7]
                .wrapping_add(sigma1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(words[index]);
            let sigma0 =
                work[0].rotate_right(2) ^ work[0].rotate_right(13) ^ work[0].rotate_right(22);
            let maj = (work[0] & work[1]) ^ (work[0] & work[2]) ^ (work[1] & work[2]);
            let temp2 = sigma0.wrapping_add(maj);
            work[7] = work[6];
            work[6] = work[5];
            work[5] = work[4];
            work[4] = work[3].wrapping_add(temp1);
            work[3] = work[2];
            work[2] = work[1];
            work[1] = work[0];
            work[0] = temp1.wrapping_add(temp2);
        }
        for (slot, value) in state.iter_mut().zip(work) {
            *slot = slot.wrapping_add(value);
        }
    }

    let mut hex = String::with_capacity(64);
    for word in state {
        write!(hex, "{word:08x}").expect("writing to a String cannot fail");
    }
    hex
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
fn guideline_id_parse_validates_and_normalizes() {
    assert_eq!(
        GuidelineId::parse("app-error").expect("bare id").as_str(),
        "M-APP-ERROR"
    );
    assert_eq!(
        GuidelineId::parse("m-app-error")
            .expect("lowercase id")
            .as_str(),
        "M-APP-ERROR"
    );
    assert_eq!(
        GuidelineId::parse("M-APP-ERROR")
            .expect("prefixed id")
            .as_str(),
        "M-APP-ERROR"
    );
    assert!(GuidelineId::parse("").is_none());
    assert!(GuidelineId::parse("M-").is_none());
    assert!(GuidelineId::parse("foo bar").is_none());
    assert!(GuidelineId::parse("-").is_none());
    assert!(GuidelineId::parse("M---").is_none());
    assert!(GuidelineId::parse("M--FOO-").is_none());
    assert!(GuidelineId::parse("M-FOO--BAR").is_none());
}

#[test]
fn guideline_lookup_rejects_malformed_ids() {
    assert!(corpus().guideline("").is_none());
    assert!(corpus().guideline("M-").is_none());
    assert!(corpus().guideline("foo bar").is_none());
}

#[test]
fn sections_keep_upstream_order_and_keep_empty_sections() {
    let parsed = corpus();
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    let expected = vec![
        "AI Guidelines",
        "Application Guidelines",
        "Correctness Guidelines",
        "Documentation",
        "FFI Guidelines",
        "Library Guidelines",
        "Macros Guidelines",
        "Performance Guidelines",
        "Project Guidelines",
        "Safety",
        "Universal Guidelines",
        "Libraries / Building Guidelines",
        "Libraries / Interoperability Guidelines",
        "Libraries / Resilience Guidelines",
        "Libraries / UX Guidelines",
    ];
    assert_eq!(titles, expected);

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
fn parser_uses_dash_line_as_separator_only_before_heading_or_end() {
    let text = "\
# Document Title

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

Body before.

---

Body after the horizontal rule.

## Second rule (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.

---

# Second Section

## Third rule (M-THIRD) { #M-THIRD }

<why>third reason</why>

Third body.

---
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["First Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND", "M-THIRD"]);
    let first = parsed.guideline("M-FIRST").expect("first rule exists");
    assert!(
        first
            .body
            .contains("---\n\nBody after the horizontal rule.")
    );
    let second = parsed.guideline("M-SECOND").expect("second rule exists");
    assert_eq!(second.body, "Second body.");
}

#[test]
fn duplicate_guideline_ids_keep_first_definition_for_lookup() {
    let text = "\
# Duplicate Test

---

# Section

## First copy (M-DUP) { #M-DUP }

<why>first reason</why>

First body.

## Second copy (M-DUP) { #M-DUP }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    assert_eq!(parsed.guidelines().count(), 2);
    let found = parsed.guideline("M-DUP").expect("duplicate id exists");
    assert_eq!(found.title, "First copy");
    assert_eq!(found.why, "first reason");
}

#[test]
fn parser_does_not_open_fence_on_backtick_info_string() {
    let text = "---\n\n# Test Section\n\n\
        ## Rule (M-RULE) { #M-RULE }\n\n<why>reason</why>\n\n\
        ```inline```\n\nAfter inline code.\n";
    let parsed = Corpus::parse(text);
    let rule = parsed.guideline("M-RULE").expect("rule exists");
    assert!(rule.body.contains("```inline```"));
    assert!(rule.body.contains("After inline code."));
}

#[test]
fn parser_handles_tilde_fences() {
    let text = "\
# Doc

---

# Test Section

## Rule (M-FIRST) { #M-FIRST }

<why>reason</why>

~~~rust~extra
# not a heading
## Fake (M-FAKE) { #M-FAKE }
~~~

After.

# Second Section

## Real (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Test Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
    assert!(parsed.guideline("M-FAKE").is_none());
    let rule = parsed.guideline("M-FIRST").expect("rule exists");
    assert!(rule.body.contains("~~~rust~extra"));
    assert!(rule.body.contains("# not a heading"));
    assert!(rule.body.contains("After."));
}

#[test]
fn parser_handles_blockquote_fences() {
    // Guards the `>``` ` shape from `guidelines/all.txt:1080`: `Corpus::parse`
    // cannot distinguish a closed blockquote fence from one closed when the
    // blockquote ends.
    let text = "\
# Doc

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

> ```rust
> let value = 1;
>```

Body after.
";
    let parsed = Corpus::parse(text);
    assert_eq!(parsed.sections().len(), 1);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST"]);
    let rule = parsed.guideline("M-FIRST").expect("rule exists");
    assert!(rule.body.contains("> ```rust"));
    assert!(rule.body.contains("> let value = 1;"));
    assert!(rule.body.contains("Body after."));
}

#[test]
fn blockquote_prefix_consumes_optional_space_after_marker() {
    // `Corpus::parse` keeps these lines and sections whether or not the
    // optional space after `>` is consumed, so this test cannot catch that
    // regression. The direct check is the unit test
    // `corpus::tests::fence_state_accepts_four_spaces_after_blockquote_marker`.
    let text = "\
# Doc

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

>    > ```rust
>    > let value = 1;
>    > ```

# Second Section

## Second rule (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["First Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
    let first = parsed.guideline("M-FIRST").expect("first rule exists");
    assert!(first.body.contains(">    > ```rust"));
    assert!(first.body.contains(">    > let value = 1;"));
    assert!(first.body.contains(">    > ```"));
}

#[test]
fn unclosed_blockquote_fence_ends_with_blockquote() {
    let text = "\
# Doc

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

> ```rust
> let value = 1;

# Second Section

## Second rule (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["First Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
}

#[test]
fn blockquote_fence_line_inside_top_level_fence_does_not_close_it() {
    let text = "\
# Doc

---

# Test Section

## Rule (M-FIRST) { #M-FIRST }

<why>reason</why>

```markdown
> ```
# still fenced
## Fake (M-FAKE) { #M-FAKE }
```

After.

# Second Section

## Real (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Test Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
    assert!(parsed.guideline("M-FAKE").is_none());
    let rule = parsed.guideline("M-FIRST").expect("rule exists");
    assert!(rule.body.contains("> ```"));
    assert!(rule.body.contains("# still fenced"));
    assert!(rule.body.contains("After."));
}

#[test]
fn indented_four_space_fence_is_not_a_fence() {
    let text = "\
# Doc

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

    ```rust
    let value = 1;

# Second Section

## Second rule (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["First Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
    let first = parsed.guideline("M-FIRST").expect("first rule exists");
    assert!(first.body.contains("    ```rust"));
}

#[test]
fn indented_three_space_fence_is_a_fence() {
    let text = "\
# Doc

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

   ```rust
# not a heading
## Fake (M-FAKE) { #M-FAKE }
   ```

# Second Section

## Second rule (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["First Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
    assert!(parsed.guideline("M-FAKE").is_none());
    let first = parsed.guideline("M-FIRST").expect("first rule exists");
    assert!(first.body.contains("   ```rust"));
    assert!(first.body.contains("# not a heading"));
    assert!(first.body.contains("   ```"));
}

#[test]
fn four_backtick_fence_contains_three_backtick_lines() {
    let text = "\
# Doc

---

# Test Section

## Rule (M-FIRST) { #M-FIRST }

<why>reason</why>

````markdown
```rust
let value = 1;
```
# still fenced
## Fake (M-FAKE) { #M-FAKE }
```not-a-close
````

After.

# Second Section

## Real (M-SECOND) { #M-SECOND }

<why>second reason</why>

Second body.
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Test Section", "Second Section"]);
    let ids: Vec<&str> = parsed.guidelines().map(|g| g.id.as_str()).collect();
    assert_eq!(ids, vec!["M-FIRST", "M-SECOND"]);
    assert!(parsed.guideline("M-FAKE").is_none());
    let rule = parsed.guideline("M-FIRST").expect("rule exists");
    assert!(rule.body.contains("```rust"));
    assert!(rule.body.contains("# still fenced"));
    assert!(rule.body.contains("```not-a-close"));
    assert!(rule.body.contains("After."));
}

#[test]
fn indented_dash_line_before_heading_stays_in_body() {
    let text = "\
# Doc

---

# First Section

## First rule (M-FIRST) { #M-FIRST }

<why>first reason</why>

Body.

    ---

# Second Section
";
    let parsed = Corpus::parse(text);
    let titles: Vec<&str> = parsed
        .sections()
        .iter()
        .map(|section| section.title.as_str())
        .collect();
    assert_eq!(titles, vec!["First Section", "Second Section"]);
    let first = parsed.guideline("M-FIRST").expect("first rule exists");
    assert!(first.body.contains("Body.\n\n    ---"));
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
