//! Signal vocabulary, rule table, and source signal detectors.

use std::fmt;

/// Signal detected in source text, a manifest, or a repository layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Signal {
    /// A Rust `unsafe` block or function.
    UnsafeCode,
    /// An FFI marker such as `extern "C"` or `#[no_mangle]`.
    Ffi,
    /// A `macro_rules!` definition in source.
    MacroRules,
    /// A `proc-macro = true` entry or `crate-type = ["proc-macro"]` in a manifest.
    ProcMacro,
    /// An `async fn` or `.await` in source.
    Async,
    /// A panic-prone macro or method call in source.
    Panic,
    /// A static or thread-local item in source.
    Statics,
    /// A test attribute in source.
    TestAttribute,
    /// A `tests/` directory in a repository.
    TestsDirectory,
    /// A package with a library target.
    LibraryTarget,
    /// A package with only a binary target.
    BinaryOnly,
    /// A `[workspace]` table in a manifest.
    Workspace,
    /// A `[features]` table in a manifest.
    Features,
    /// A package name ending in `-sys`.
    SysCrate,
}

/// Set of signals detected during one scan, keyed by [`Signal`] variant.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SignalSet {
    /// One bit per [`Signal`] variant.
    bits: u16,
}

impl SignalSet {
    /// Every signal in enum order.
    const ALL: [Signal; 14] = [
        Signal::UnsafeCode,
        Signal::Ffi,
        Signal::MacroRules,
        Signal::ProcMacro,
        Signal::Async,
        Signal::Panic,
        Signal::Statics,
        Signal::TestAttribute,
        Signal::TestsDirectory,
        Signal::LibraryTarget,
        Signal::BinaryOnly,
        Signal::Workspace,
        Signal::Features,
        Signal::SysCrate,
    ];

    /// Return the bit reserved for `signal`.
    const fn bit(signal: Signal) -> u16 {
        match signal {
            Signal::UnsafeCode => 1 << 0,
            Signal::Ffi => 1 << 1,
            Signal::MacroRules => 1 << 2,
            Signal::ProcMacro => 1 << 3,
            Signal::Async => 1 << 4,
            Signal::Panic => 1 << 5,
            Signal::Statics => 1 << 6,
            Signal::TestAttribute => 1 << 7,
            Signal::TestsDirectory => 1 << 8,
            Signal::LibraryTarget => 1 << 9,
            Signal::BinaryOnly => 1 << 10,
            Signal::Workspace => 1 << 11,
            Signal::Features => 1 << 12,
            Signal::SysCrate => 1 << 13,
        }
    }

    /// Mark `signal` as detected.
    pub(crate) fn insert(&mut self, signal: Signal) {
        self.bits |= Self::bit(signal);
    }

    /// Add every signal in `other` to this set.
    pub(crate) fn merge(&mut self, other: Self) {
        self.bits |= other.bits;
    }

    /// Return `true` when `signal` was detected.
    pub(crate) fn contains(self, signal: Signal) -> bool {
        self.bits & Self::bit(signal) != 0
    }

    /// Iterate over detected signals in enum order.
    pub(crate) fn iter(self) -> impl Iterator<Item = Signal> {
        Self::ALL
            .into_iter()
            .filter(move |signal| self.contains(*signal))
    }
}

impl fmt::Debug for SignalSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// Guideline id or section slug selected by a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// One guideline selected by its normalized id.
    Guideline(&'static str),
    /// Every guideline in the section selected by its slug.
    Section(&'static str),
}

/// One rule mapping a signal to guidelines and a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule {
    /// Signal that activates the rule.
    pub(crate) signal: Signal,
    /// Guideline ids or section slugs selected by the rule.
    pub(crate) targets: &'static [Target],
    /// One-line reason shown for every selected guideline.
    pub(crate) reason: &'static str,
}

/// Rule table for routing source, manifest, and repository signals.
pub(crate) static RULES: &[Rule] = &[
    Rule {
        signal: Signal::UnsafeCode,
        targets: &[
            Target::Guideline("M-UNSAFE"),
            Target::Guideline("M-UNSAFE-IMPLIES-UB"),
            Target::Guideline("M-UNSOUND"),
        ],
        reason: "`unsafe` block or item needs a safety reason and must stay sound",
    },
    Rule {
        signal: Signal::Ffi,
        targets: &[Target::Section("ffi-guidelines")],
        reason: r#"`extern "C"`, `no_mangle`, or `repr(C)` crosses the FFI boundary"#,
    },
    Rule {
        signal: Signal::MacroRules,
        targets: &[Target::Section("macros-guidelines")],
        reason: "`macro_rules!` defines a declarative macro in source",
    },
    Rule {
        signal: Signal::ProcMacro,
        targets: &[Target::Section("macros-guidelines")],
        reason: r#"`proc-macro = true` or `crate-type = ["proc-macro"]` declares a procedural macro crate"#,
    },
    Rule {
        signal: Signal::Async,
        targets: &[Target::Guideline("M-YIELD-POINTS")],
        reason: "`async fn` or `.await` needs yield points in long-running work",
    },
    Rule {
        signal: Signal::Panic,
        targets: &[
            Target::Guideline("M-PANIC-CONTINUATION"),
            Target::Guideline("M-PANIC-IS-STOP"),
            Target::Guideline("M-PANIC-MESSAGE"),
            Target::Guideline("M-PANIC-ON-BUG"),
        ],
        reason: "`panic!`, `unwrap(`, or `expect(` can stop the program",
    },
    Rule {
        signal: Signal::Statics,
        targets: &[Target::Guideline("M-AVOID-STATICS")],
        reason: "`static mut`, `thread_local!`, or `lazy_static!` adds shared state",
    },
    Rule {
        signal: Signal::TestAttribute,
        targets: &[
            Target::Guideline("M-INTEGRATION-TESTS"),
            Target::Guideline("M-TEST-UTIL"),
            Target::Guideline("M-TAUTOLOGICAL-TESTS"),
        ],
        reason: "`#[cfg(test)]` or `#[test]` marks test code",
    },
    Rule {
        signal: Signal::TestsDirectory,
        targets: &[
            Target::Guideline("M-INTEGRATION-TESTS"),
            Target::Guideline("M-TEST-UTIL"),
            Target::Guideline("M-TAUTOLOGICAL-TESTS"),
        ],
        reason: "`tests/` directory holds integration tests",
    },
    Rule {
        signal: Signal::LibraryTarget,
        targets: &[
            Target::Section("libraries-building-guidelines"),
            Target::Section("libraries-interoperability-guidelines"),
            Target::Section("libraries-resilience-guidelines"),
            Target::Section("libraries-ux-guidelines"),
        ],
        reason: "package has a library target, so library guidelines apply",
    },
    Rule {
        signal: Signal::BinaryOnly,
        targets: &[Target::Section("application-guidelines")],
        reason: "package has only a binary target, so application guidelines apply",
    },
    Rule {
        signal: Signal::Workspace,
        targets: &[Target::Section("project-guidelines")],
        reason: "`Cargo.toml` declares a `[workspace]`",
    },
    Rule {
        signal: Signal::Features,
        targets: &[Target::Section("libraries-building-guidelines")],
        reason: "`Cargo.toml` declares a `[features]` table",
    },
    Rule {
        signal: Signal::SysCrate,
        targets: &[Target::Section("libraries-building-guidelines")],
        reason: "package name ends in `-sys`, so library building guidelines apply",
    },
];

/// Return every source signal present in the code of Rust source text.
///
/// Comments, literals, and lifetimes never count as code. The source is lexed
/// once into tokens, and every source signal is matched over that token stream.
pub(crate) fn source_signals(text: &str, test_file: bool) -> SignalSet {
    let tokens: Vec<Token<'_>> = TokenIter::new(text).collect();
    match_signals(&tokens, test_file)
}

/// One Rust token that source signal matching can observe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    /// An identifier or keyword; raw identifiers keep their `r#` prefix.
    Ident(&'a str),
    /// A lifetime or label, such as `'a` or `'static`.
    Lifetime,
    /// The contents of a string literal, without its quotes or raw hashes.
    StringLit(&'a str),
    /// One punctuation character.
    Punct(char),
}

/// A single-pass iterator over the Rust tokens of source text.
struct TokenIter<'a> {
    /// Source text being scanned.
    text: &'a str,
    /// Byte offset of the next token or skipped item.
    index: usize,
}

impl<'a> TokenIter<'a> {
    /// Create a token iterator at the start of `text`.
    fn new(text: &'a str) -> Self {
        Self { text, index: 0 }
    }
}

impl<'a> Iterator for TokenIter<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let text = self.text;
            let rest = text.get(self.index..)?;
            let ch = rest.chars().next()?;
            if ch.is_whitespace() {
                self.index += ch.len_utf8();
                continue;
            }
            if rest.starts_with("//") {
                self.index = line_end(text, self.index);
                continue;
            }
            if rest.starts_with("/*") {
                self.index = block_comment_end(text, self.index);
                continue;
            }
            if ch == '"' {
                let (content, end) = string_literal_bounds(text, self.index);
                self.index = end;
                return Some(Token::StringLit(content));
            }
            if let Some((quote, hashes)) = raw_string_prefix(text, self.index) {
                let (content, end) = raw_string_bounds(text, quote, hashes);
                let is_str = text.as_bytes().get(self.index) == Some(&b'r');
                self.index = end;
                if is_str {
                    return Some(Token::StringLit(content));
                }
                continue;
            }
            let bytes = text.as_bytes();
            if matches!(bytes.get(self.index).copied(), Some(b'b' | b'c'))
                && bytes.get(self.index + 1) == Some(&b'"')
            {
                let (_, end) = string_literal_bounds(text, self.index + 1);
                self.index = end;
                continue;
            }
            if bytes.get(self.index) == Some(&b'b')
                && bytes.get(self.index + 1) == Some(&b'\'')
                && let Some(end) = char_literal_end(text, self.index + 1)
            {
                self.index = end;
                continue;
            }
            if ch == '\'' {
                if let Some(end) = char_literal_end(text, self.index) {
                    self.index = end;
                } else {
                    self.index = lifetime_end(text, self.index);
                    return Some(Token::Lifetime);
                }
                continue;
            }
            if ch.is_ascii_digit() {
                self.index = number_end(text, self.index);
                continue;
            }
            if is_ident_char(ch) {
                let start = self.index;
                self.index = ident_end(text, self.index);
                return Some(Token::Ident(&text[start..self.index]));
            }
            self.index += ch.len_utf8();
            return Some(Token::Punct(ch));
        }
    }
}

/// Return the index of the newline ending the line comment starting at `start`.
fn line_end(text: &str, start: usize) -> usize {
    text.as_bytes()[start..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(text.len(), |offset| start + offset)
}

/// Return the index just past the block comment opened at `start`, counting nested comments.
///
/// An unterminated comment runs to the end of the text.
fn block_comment_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut index = start;
    while index < bytes.len() {
        if bytes[index..].starts_with(b"/*") {
            depth += 1;
            index += 2;
        } else if bytes[index..].starts_with(b"*/") {
            depth -= 1;
            index += 2;
            if depth == 0 {
                return index;
            }
        } else {
            index += 1;
        }
    }
    bytes.len()
}

/// Return a string literal's contents and the index just past its closing quote.
///
/// A backslash escapes the next byte. An unterminated string runs to the end of
/// the text.
fn string_literal_bounds(text: &str, open: usize) -> (&str, usize) {
    let bytes = text.as_bytes();
    let content_start = open + 1;
    let mut index = content_start;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'"' => return (&text[content_start..index], index + 1),
            _ => index += 1,
        }
    }
    (&text[content_start..], bytes.len())
}

/// Return the quote index and hash count of a raw string prefix starting at `start`.
///
/// Recognizes `r`, `br`, and `cr` prefixes followed by any number of `#` and a
/// quote. A raw identifier such as `r#type` returns `None`.
fn raw_string_prefix(text: &str, start: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut index = match bytes.get(start).copied()? {
        b'r' => start + 1,
        b'b' | b'c' if bytes.get(start + 1) == Some(&b'r') => start + 2,
        _ => return None,
    };
    let hash_start = index;
    while bytes.get(index).copied() == Some(b'#') {
        index += 1;
    }
    (bytes.get(index).copied() == Some(b'"')).then_some((index, index - hash_start))
}

/// Return a raw string's contents and the index just past its closing hash sequence.
///
/// An unterminated raw string runs to the end of the text.
fn raw_string_bounds(text: &str, quote: usize, hashes: usize) -> (&str, usize) {
    let bytes = text.as_bytes();
    let content_start = quote + 1;
    let mut index = content_start;
    while index < bytes.len() {
        if bytes[index] == b'"'
            && bytes
                .get(index + 1..index + 1 + hashes)
                .is_some_and(|tail| tail.iter().all(|&byte| byte == b'#'))
        {
            return (&text[content_start..index], index + 1 + hashes);
        }
        index += 1;
    }
    (&text[content_start..], bytes.len())
}

/// Return the index just past the char literal opened at `open`, or `None` for a lifetime or label.
///
/// As in the Rust lexer, a quote opens a char literal when an escape follows it
/// or when the character after next is a quote. After an escape, the search for
/// the closing quote stops at the end of the line.
fn char_literal_end(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(open) != Some(&b'\'') {
        return None;
    }
    let first = next_char(text, open + 1)?;
    if first == '\\' {
        let mut index = open + 1 + first.len_utf8();
        let escaped = next_char(text, index)?;
        index += escaped.len_utf8();
        while index < bytes.len() {
            match bytes[index] {
                b'\'' => return Some(index + 1),
                b'\n' => return None,
                _ => index += 1,
            }
        }
        None
    } else {
        let close = open + 1 + first.len_utf8();
        (bytes.get(close) == Some(&b'\'')).then_some(close + 1)
    }
}

/// Return the index just past the lifetime or label opened at `quote`.
fn lifetime_end(text: &str, quote: usize) -> usize {
    let start = quote + 1;
    ident_chars_end(text, raw_ident_after(text, start).unwrap_or(start))
}

/// Return the index just past the identifier starting at `start`.
fn ident_end(text: &str, start: usize) -> usize {
    ident_chars_end(text, raw_ident_after(text, start).unwrap_or(start))
}

/// Return the index after `r#` at `index` when a raw identifier follows.
fn raw_ident_after(text: &str, index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let after_prefix = index + 2;
    (bytes.get(index) == Some(&b'r')
        && bytes.get(index + 1) == Some(&b'#')
        && next_char(text, after_prefix).is_some_and(is_ident_char))
    .then_some(after_prefix)
}

/// Return the index just past the identifier characters starting at `start`.
fn ident_chars_end(text: &str, start: usize) -> usize {
    let mut index = start;
    while let Some(ch) = next_char(text, index) {
        if !is_ident_char(ch) {
            break;
        }
        index += ch.len_utf8();
    }
    index
}

/// Return the index just past the numeric literal starting at `start`.
fn number_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut index = start;
    while bytes
        .get(index)
        .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        index += 1;
    }
    if bytes.get(index) == Some(&b'.') && bytes.get(index + 1).is_some_and(u8::is_ascii_digit) {
        index += 1;
        while bytes
            .get(index)
            .is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            index += 1;
        }
    }
    index
}

/// Return the character at byte offset `index` of `text`.
fn next_char(text: &str, index: usize) -> Option<char> {
    text.get(index..).and_then(|rest| rest.chars().next())
}

/// Return `true` when `ch` can be part of a Rust identifier.
fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Match all seven source signals over one token stream.
fn match_signals(tokens: &[Token<'_>], test_file: bool) -> SignalSet {
    let mut found = SignalSet::default();
    let mut repr = ReprScanner::default();
    let mut test_end = 0;
    for (index, token) in tokens.iter().copied().enumerate() {
        if repr.observe(tokens, index, token) {
            found.insert(Signal::Ffi);
        }
        if !test_file && index >= test_end && is_test_attribute(&tokens[index..]) {
            test_end = index + test_item_len(&tokens[index..]);
        }
        match_signal_at(
            tokens,
            index,
            token,
            test_file || index < test_end,
            &mut found,
        );
    }
    found
}

/// Match the signals that start at `tokens[index]`.
fn match_signal_at(
    tokens: &[Token<'_>],
    index: usize,
    token: Token<'_>,
    test_code: bool,
    found: &mut SignalSet,
) {
    let next = tokens.get(index + 1).copied();
    match token {
        Token::Ident("unsafe") => {
            if matches!(
                next,
                Some(Token::Punct('{') | Token::Ident("fn" | "extern" | "impl" | "trait"))
            ) {
                found.insert(Signal::UnsafeCode);
            }
        }
        Token::Ident("extern") => {
            if matches!(next, Some(Token::StringLit("C" | "C-unwind"))) {
                found.insert(Signal::Ffi);
            }
        }
        Token::Ident("no_mangle") => found.insert(Signal::Ffi),
        Token::Ident("macro_rules") => {
            if matches!(next, Some(Token::Punct('!'))) {
                found.insert(Signal::MacroRules);
            }
        }
        Token::Ident("async") => {
            if matches!(next, Some(Token::Ident("fn"))) {
                found.insert(Signal::Async);
            }
        }
        Token::Punct('.') => {
            if matches!(next, Some(Token::Ident("await"))) {
                found.insert(Signal::Async);
            }
        }
        Token::Ident("panic") if !test_code => {
            if matches!(next, Some(Token::Punct('!'))) {
                found.insert(Signal::Panic);
            }
        }
        Token::Ident("unwrap" | "expect") if !test_code => {
            if matches!(next, Some(Token::Punct('('))) {
                found.insert(Signal::Panic);
            }
        }
        Token::Ident("static") => {
            if matches!(next, Some(Token::Ident("mut"))) {
                found.insert(Signal::Statics);
            }
        }
        Token::Ident("thread_local" | "lazy_static") => {
            if matches!(next, Some(Token::Punct('!'))) {
                found.insert(Signal::Statics);
            }
        }
        Token::Punct('#') if is_test_attribute(&tokens[index..]) => {
            found.insert(Signal::TestAttribute);
        }
        _ => {}
    }
}

/// Return `true` when tokens start with `#[test]` or `#[cfg(test)]`.
fn is_test_attribute(tokens: &[Token<'_>]) -> bool {
    matches!(
        tokens,
        [
            Token::Punct('#'),
            Token::Punct('['),
            Token::Ident("test"),
            Token::Punct(']'),
            ..
        ] | [
            Token::Punct('#'),
            Token::Punct('['),
            Token::Ident("cfg"),
            Token::Punct('('),
            Token::Ident("test"),
            Token::Punct(')'),
            Token::Punct(']'),
            ..
        ]
    )
}

/// Count tokens through an attributed item, including an unfinished item.
///
/// This is deliberately a delimiter scan, not a Rust parser. Attribute lists,
/// parameter lists, bracketed types and const generic blocks cannot end an
/// item; ordinary item bodies end at their closing brace. Items such as
/// constants and imports instead end at their top-level semicolon.
fn test_item_len(tokens: &[Token<'_>]) -> usize {
    let mut delimiters = Vec::new();
    let mut angles = 0_usize;
    let mut body = false;
    let mut semicolon_item = false;
    let mut initializer = false;
    for (index, token) in tokens.iter().copied().enumerate() {
        if delimiters.is_empty() && angles == 0 && !initializer {
            match token {
                Token::Ident("static" | "type" | "use" | "let") => semicolon_item = true,
                Token::Ident("const") => {
                    // `const fn` (possibly with qualifiers) has a body, unlike a constant.
                    semicolon_item = !tokens[index + 1..]
                        .iter()
                        .find(|token| {
                            !matches!(
                                token,
                                Token::Ident("unsafe" | "async" | "extern") | Token::StringLit(_)
                            )
                        })
                        .is_some_and(|token| *token == Token::Ident("fn"));
                }
                Token::Punct('=') if semicolon_item => initializer = true,
                _ => {}
            }
        }
        match token {
            Token::Punct(';') if delimiters.is_empty() => return index + 1,
            Token::Punct('<') if delimiters.is_empty() && !initializer => angles += 1,
            Token::Punct('>') if delimiters.is_empty() && !initializer => {
                if index == 0 || tokens[index - 1] != Token::Punct('-') {
                    angles = angles.saturating_sub(1);
                }
            }
            Token::Punct(open @ ('(' | '[' | '{')) => {
                if open == '{' && delimiters.is_empty() && angles == 0 && !semicolon_item {
                    body = true;
                }
                delimiters.push(match open {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                });
            }
            Token::Punct(close @ (')' | ']' | '}')) if delimiters.last() == Some(&close) => {
                delimiters.pop();
                if body && delimiters.is_empty() {
                    return index + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// State of open parentheses while looking for a `repr(...)` list naming `C`.
#[derive(Debug, Default)]
struct ReprScanner {
    /// One entry per open parenthesis; only parentheses after `repr` carry state.
    parens: Vec<Option<ReprList>>,
}

impl ReprScanner {
    /// Observe one token and return `true` when a closed `repr` list names `C`.
    fn observe(&mut self, tokens: &[Token<'_>], index: usize, token: Token<'_>) -> bool {
        match token {
            Token::Punct('(') => {
                self.add_token(token);
                let opens_repr = index > 0 && matches!(tokens[index - 1], Token::Ident("repr"));
                self.parens.push(opens_repr.then(ReprList::default));
                false
            }
            Token::Punct(')') => {
                let names_c = matches!(
                    self.parens.pop(),
                    Some(Some(list)) if list.names_c || list.item == ReprItem::C
                );
                self.add_token(token);
                names_c
            }
            Token::Punct(',') => {
                if let Some(Some(list)) = self.parens.last_mut() {
                    list.finish_item();
                }
                false
            }
            _ => {
                self.add_token(token);
                false
            }
        }
    }

    /// Add `token` to the current item of the innermost open `repr` list.
    fn add_token(&mut self, token: Token<'_>) {
        if let Some(Some(list)) = self.parens.last_mut() {
            list.add_token(token);
        }
    }
}

/// An open `repr(...)` list while scanning tokens.
#[derive(Debug, Default)]
struct ReprList {
    /// A completed top-level item names `C`.
    names_c: bool,
    /// Shape of the current top-level item.
    item: ReprItem,
}

impl ReprList {
    /// Add one token to the current top-level item.
    fn add_token(&mut self, token: Token<'_>) {
        self.item = if self.item == ReprItem::Empty && matches!(token, Token::Ident("C")) {
            ReprItem::C
        } else {
            ReprItem::Other
        };
    }

    /// Finish the current top-level item at a comma.
    fn finish_item(&mut self) {
        self.names_c |= self.item == ReprItem::C;
        self.item = ReprItem::Empty;
    }
}

/// Shape of the current top-level item inside a `repr(...)` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ReprItem {
    /// No token seen since the opening parenthesis or last comma.
    #[default]
    Empty,
    /// The item is exactly one `C` identifier.
    C,
    /// The item is anything else.
    Other,
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{RULES, Signal, SignalSet, Target, source_signals as detect_source_signals};
    use crate::corpus::corpus;

    /// Return every source signal in enum order for test assertions.
    fn source_signals(text: &str) -> Vec<Signal> {
        detect_source_signals(text, false).iter().collect()
    }

    /// No signal at all.
    const NONE: [Signal; 0] = [];

    /// Every signal word, written as it reads in code.
    const SIGNAL_WORDS: &str = "unsafe { } extern \"C\" extern \"C-unwind\" #[no_mangle] \
        #[repr(C)] macro_rules! async fn x.await panic!() x.unwrap() static mut thread_local! \
        #[cfg(test)] #[test]";

    /// Assert that `text` yields `signal` through [`source_signals`].
    #[track_caller]
    fn assert_signal(text: &str, signal: Signal) {
        let signals = source_signals(text);
        assert!(
            signals.contains(&signal),
            "missing {signal:?} in {signals:?} for {text:?}"
        );
    }

    /// Assert that `text` yields no `signal` through [`source_signals`].
    #[track_caller]
    fn assert_no_signal(text: &str, signal: Signal) {
        let signals = source_signals(text);
        assert!(
            !signals.contains(&signal),
            "unexpected {signal:?} in {signals:?} for {text:?}"
        );
    }

    /// Assert that `hidden` yields no signal and that code after it still does.
    fn assert_hides_signals(hidden: &str) {
        assert_eq!(source_signals(hidden), NONE, "hidden: {hidden:?}");
        assert_eq!(
            source_signals(&format!("{hidden}\nunsafe {{ panic!() }}")),
            [Signal::UnsafeCode, Signal::Panic],
            "code after: {hidden:?}"
        );
    }

    #[test]
    fn detects_unsafe_blocks_and_functions() {
        for code in [
            "unsafe { *ptr }",
            "pub unsafe fn call() {}",
            "unsafe impl Send for Thing {}",
            "unsafe trait Marker {}",
            "unsafe\nfn call() {}",
            "unsafe\n  {\n    *ptr = 1;\n  }",
        ] {
            assert_eq!(source_signals(code), [Signal::UnsafeCode], "code: {code:?}");
        }
        assert_eq!(
            source_signals("unsafe extern \"C\" fn call() {}"),
            [Signal::UnsafeCode, Signal::Ffi]
        );
        for code in [
            "fn safe() {}",
            "#[forbid(unsafe_code)]",
            "let unsafe_value = 1;",
            "let my_unsafe = 1;",
            "unsafe_code!();",
            "unsafe()",
            "unsafe",
        ] {
            assert_eq!(source_signals(code), NONE, "code: {code:?}");
        }
    }

    #[test]
    fn detects_ffi_markers() {
        for code in [
            "extern \"C\" fn call() {}",
            "extern \"C-unwind\" fn call() {}",
            "#[no_mangle]\npub fn call() {}",
            "#[unsafe(no_mangle)]\npub fn call() {}",
            "#[unsafe(no_mangle)]\npub extern \"C\" fn call() {}",
            "#[repr(C)]\npub struct Pair { a: u8, b: u8 }",
            "#[repr(C, packed)]\npub struct Packed { a: u8, b: u32 }",
            "#[repr(C, u8)]\npub enum Tag { A, B }",
            "#[repr(u8, C)]\npub enum Tag { A, B }",
            "#[repr(align(8), C)]\npub struct Aligned { a: u8 }",
        ] {
            assert_eq!(source_signals(code), [Signal::Ffi], "code: {code:?}");
        }
        assert_eq!(source_signals("#[repr(Rust)]\nstruct Hidden;"), NONE);
    }

    #[test]
    fn detects_repr_c_in_multiline_list_and_after_unclosed_repr() {
        for code in [
            "#[repr(\n    u8,\n    C,\n)]\npub enum Tag { A, B }",
            "// repr(\n#[repr(u8, C)]\npub enum Tag { A, B }",
            "// repr( repr(\n#[repr(align(8), C)]\npub struct Aligned { a: u8 }",
        ] {
            assert_eq!(source_signals(code), [Signal::Ffi], "code: {code:?}");
        }
        for code in [
            "#[repr(u8, C2)]\npub enum Tag { A, B }",
            "#[repr(C,",
            "// repr(\nenum Tag { A,\nC,\n}",
        ] {
            assert_eq!(source_signals(code), NONE, "code: {code:?}");
        }
    }

    #[test]
    fn ignores_repr_inside_identifiers_and_c_inside_nested_lists() {
        for code in [
            "// my_repr(u8, C)\nfn call() {}",
            "let value = Myrepr(C);",
            "#[repr(foo(a, C, b))]\nstruct Wrapped;",
            "#[repr(align(C), u8)]\nstruct Wrapped;",
        ] {
            assert_eq!(source_signals(code), NONE, "code: {code:?}");
        }
    }

    #[test]
    fn detects_macro_rules() {
        assert_eq!(
            source_signals("macro_rules! make { () => {}; }"),
            [Signal::MacroRules]
        );
        assert_eq!(source_signals("fn make() {}"), NONE);
    }

    #[test]
    fn detects_async_functions_and_awaits() {
        for code in [
            "async fn run() {}",
            "async\nfn run() {}",
            "async /* gap */ fn run() {}",
            "let value = fetch().await",
            "let value = fetch().await;",
            "let value = fetch().await?;",
            "let _ = foo.await_result; foo.await;",
        ] {
            assert_eq!(source_signals(code), [Signal::Async], "code: {code:?}");
        }
        for code in [
            "let _ = foo.await_result;",
            "fn run() {}",
            "my_async fn run() {}",
        ] {
            assert_eq!(source_signals(code), NONE, "code: {code:?}");
        }
    }

    #[test]
    fn detects_panic_and_unwrap_calls() {
        for code in [
            "panic!(\"boom\");",
            "let value = option.unwrap();",
            "let value = result.expect(\"value\");",
            "fn my_unwrap(x: Option<i32>) { x.unwrap(); }",
        ] {
            assert_eq!(source_signals(code), [Signal::Panic], "code: {code:?}");
        }
        for code in [
            "fn my_unwrap(x: i32) {}",
            "fn my_expect(x: i32) {}",
            "fn safe() {}",
            "my_panic!(\"boom\");",
        ] {
            assert_eq!(source_signals(code), NONE, "code: {code:?}");
        }
    }

    #[test]
    fn detects_static_and_thread_local_state() {
        for code in [
            "static mut COUNT: u32 = 0;",
            "thread_local! { static NAME: Cell<u8> = Cell::new(0); }",
            "lazy_static! { static ref NAME: String = String::new(); }",
        ] {
            assert_eq!(source_signals(code), [Signal::Statics], "code: {code:?}");
        }
        for code in [
            "const LIMIT: usize = 4;",
            "my_thread_local! { static NAME: Cell<u8> = Cell::new(0); }",
            "my_lazy_static! { static ref NAME: String = String::new(); }",
        ] {
            assert_eq!(source_signals(code), NONE, "code: {code:?}");
        }
    }

    #[test]
    fn static_mut_counts_only_as_a_static_item_declaration() {
        for declared in [
            "static mut X: u8 = 0;",
            "pub static mut X: u8 = 0;",
            "pub(crate) static mut X: u8 = 0;",
            "#[used]\nstatic mut X: u8 = 0;",
            "static\n    mut X: u8 = 0;",
            "unsafe extern \"C\" { static mut errno: i32; }",
            "fn name() -> &'static str { \"x\" }\nstatic mut X: u8 = 0;",
        ] {
            assert_signal(declared, Signal::Statics);
        }
        for not_declared in [
            "fn f(x: &'static mut u8) -> u8 { *x }",
            "fn f<'a>(x: &'a mut u8) {}",
            "fn f(x: &mut u8) {}",
            "fn f(x: *mut u8, y: *const u8) {}",
            "fn f(x: *const &'static mut u8) {}",
            "static X: &'static mut [u8] = &mut [];",
            "struct Holder { slot: &'static mut u8 }",
            "static mutex: Mutex<u8> = Mutex::new(0);",
        ] {
            assert_no_signal(not_declared, Signal::Statics);
        }
    }

    #[test]
    fn static_mut_counts_across_a_comment_but_not_after_a_static_lifetime() {
        assert_eq!(
            source_signals("static /* gap */ mut X: u8 = 0;"),
            [Signal::Statics]
        );
        assert_eq!(
            source_signals("static // gap\nmut X: u8 = 0;"),
            [Signal::Statics]
        );
        assert_eq!(
            source_signals("fn f(x: &'static /* gap */ mut u8) -> u8 { *x }"),
            NONE
        );
    }

    #[test]
    fn detects_test_attributes() {
        for code in [
            "#[cfg(test)]\nmod tests {}",
            "#[test]\nfn works() {}",
            "#[ cfg(test) ]\nmod tests {}",
            "#[cfg( test )]\nmod tests {}",
        ] {
            assert_eq!(
                source_signals(code),
                [Signal::TestAttribute],
                "code: {code:?}"
            );
        }
        assert_eq!(source_signals("fn works() {}"), NONE);
    }

    #[test]
    fn ignores_panics_in_test_items_only() {
        for code in [
            "#[cfg(test)] mod tests { fn t() { Some(1).unwrap(); } }",
            "#[test] fn t() { panic!(); }",
            "#[test] #[should_panic] fn t() { x.expect(\"message\"); }",
            "#[cfg(test)] mod tests { fn t() { panic!();",
            "#[cfg(test)] const N: u8 = { 1 } + x.unwrap();",
            "#[cfg(test)] fn t<const N: usize = { 1 }>() { x.unwrap(); }",
            "#[cfg(test)] mod tests { fn helper() { x.unwrap(); } } fn f() {}",
        ] {
            assert_eq!(
                source_signals(code),
                [Signal::TestAttribute],
                "code: {code:?}"
            );
        }
        for code in [
            "fn f() { x.unwrap(); } #[test] fn t() { panic!(); }",
            "#[test] fn t() { panic!(); } fn f() { x.unwrap(); }",
            "#[cfg(test)] mod tests; fn f() { panic!(); }",
            "#[cfg(test)] const N: u8 = { 1 }; fn f() { x.unwrap(); }",
        ] {
            assert_eq!(
                source_signals(code),
                [Signal::Panic, Signal::TestAttribute],
                "code: {code:?}"
            );
        }
        assert_eq!(
            source_signals("#[test] fn t() { unsafe { x.unwrap(); } }"),
            [Signal::UnsafeCode, Signal::TestAttribute]
        );
    }

    #[test]
    fn detects_all_source_signals_together() {
        let text = r#"
            unsafe fn call() {}
            #[no_mangle] extern "C" fn ffi() {}
            macro_rules! make { () => {}; }
            async fn run() { work().await; }
            fn panic() { panic!("boom"); }
            static mut STATE: u8 = 0;
            #[test] fn check() {}
        "#;
        assert_eq!(
            source_signals(text),
            [
                Signal::UnsafeCode,
                Signal::Ffi,
                Signal::MacroRules,
                Signal::Async,
                Signal::Panic,
                Signal::Statics,
                Signal::TestAttribute,
            ]
        );
    }

    #[test]
    fn fixes_identifier_prefix_and_whitespace_edge_cases() {
        for false_positive in [
            "my_macro_rules! make { () => {}; }",
            "my_panic!(\"boom\");",
            "my_thread_local! { static NAME: Cell<u8> = Cell::new(0); }",
            "my_lazy_static! { static ref NAME: String = String::new(); }",
            "not_no_mangle",
            "my_async fn run() {}",
        ] {
            assert_eq!(
                source_signals(false_positive),
                NONE,
                "false positive: {false_positive:?}"
            );
        }
        for code in ["async\nfn run() {}", "async /* gap */ fn run() {}"] {
            assert_eq!(source_signals(code), [Signal::Async], "code: {code:?}");
        }
        for code in [
            "#[ cfg(test) ]\nmod tests {}",
            "#[cfg( test )]\nmod tests {}",
        ] {
            assert_eq!(
                source_signals(code),
                [Signal::TestAttribute],
                "code: {code:?}"
            );
        }
        assert_eq!(
            source_signals("#[unsafe(no_mangle)]\npub fn call() {}"),
            [Signal::Ffi]
        );
        assert_eq!(
            source_signals("#[unsafe(no_mangle)]\npub extern \"C\" fn call() {}"),
            [Signal::Ffi]
        );
    }

    #[test]
    fn ignores_signal_words_in_comments() {
        for hidden in [
            format!("// {SIGNAL_WORDS}"),
            format!("/// {SIGNAL_WORDS}"),
            format!("//! {SIGNAL_WORDS}"),
            format!("/* {SIGNAL_WORDS} */"),
            format!("/** {SIGNAL_WORDS} */"),
            format!("/*! {SIGNAL_WORDS} */"),
            format!("/*\n{SIGNAL_WORDS}\n*/"),
            format!("/* outer /* inner */ {SIGNAL_WORDS} /* again */ */"),
            format!("/* // {SIGNAL_WORDS} */"),
        ] {
            assert_hides_signals(&hidden);
        }
        assert_eq!(
            source_signals(&format!("/* unterminated {SIGNAL_WORDS}")),
            NONE
        );
        assert_eq!(
            source_signals("unsafe /* gap */ { x / y }"),
            [Signal::UnsafeCode]
        );
    }

    #[test]
    fn ignores_signal_words_in_string_literals() {
        let escaped = SIGNAL_WORDS.replace('"', "\\\"");
        let unquoted = SIGNAL_WORDS.replace('"', "");
        for hidden in [
            format!("let s = \"{escaped}\";"),
            format!("let s = \"first line\n{escaped}\n\";"),
            format!("let s = \"\\\\\"; let t = \"{escaped}\";"),
            format!("let s = b\"{escaped}\";"),
            format!("let s = c\"{escaped}\";"),
            format!("#[doc = \"{escaped}\"]"),
            format!("let s = r\"{unquoted} \\\";"),
            format!("let s = r#\"{SIGNAL_WORDS}\"#;"),
            format!("let s = r##\"a \"# b {SIGNAL_WORDS}\"##;"),
            format!("let s = br#\"{SIGNAL_WORDS}\"#;"),
            format!("let s = cr#\"{SIGNAL_WORDS}\"#;"),
            format!("let s = \"naïve café\"; // {SIGNAL_WORDS}"),
        ] {
            assert_hides_signals(&hidden);
        }
        assert_eq!(
            source_signals(&format!("let s = r#\"unterminated {SIGNAL_WORDS}")),
            NONE
        );
        assert_eq!(
            source_signals(&format!("let s = \"unterminated {escaped}")),
            NONE
        );
    }

    #[test]
    fn char_literals_do_not_open_strings() {
        let escaped = SIGNAL_WORDS.replace('"', "\\\"");
        for chars in [
            "'\"'",
            "b'\"'",
            "'\\''",
            "b'\\''",
            "'\\\\'",
            "'\\u{22}'",
            "'é'",
        ] {
            assert_hides_signals(&format!("let q = {chars}; let s = \"{escaped}\";"));
        }
    }

    #[test]
    fn lifetimes_and_labels_do_not_open_char_literals() {
        // Each signal sits between two quotes, where a scanner that pairs any
        // two quotes into a char literal would blank it.
        assert_eq!(
            source_signals(
                "fn first<'a>(items: &'a [u8]) -> &'a u8 { unsafe { items.get_unchecked(0) } } \
                 fn other<'b>() {}"
            ),
            [Signal::UnsafeCode]
        );
        assert_eq!(
            source_signals(
                "fn name() -> &'static str { panic!(); 'outer: loop { break 'outer; } }"
            ),
            [Signal::Panic]
        );
        assert_eq!(
            source_signals("impl Show for Pair<'_> { fn show() { panic!() } } fn pick<'a,'b>() {}"),
            [Signal::Panic]
        );
        assert_eq!(
            source_signals(
                "fn raw<'r#a>(value: &'r#a u8) -> &'r#a u8 { panic!() } fn other<'b>() {}"
            ),
            [Signal::Panic]
        );
        assert_eq!(
            source_signals(
                "fn first<'a>(items: &'a [u8]) -> &'a u8 { &items[0] } // don't use extern \"C\""
            ),
            NONE
        );
    }

    #[test]
    fn keeps_the_extern_abi_string_as_code() {
        assert_eq!(source_signals("extern \"C\" fn call() {}"), [Signal::Ffi]);
        assert_eq!(
            source_signals("pub extern \"C-unwind\" fn call() {}"),
            [Signal::Ffi]
        );
        assert_eq!(
            source_signals("unsafe extern \"C\" { fn call(); }"),
            [Signal::UnsafeCode, Signal::Ffi]
        );
        assert_eq!(
            source_signals("/* \"C\" */ extern \"C\" fn call() -> &'static str { \"text\" }"),
            [Signal::Ffi]
        );
        assert_eq!(source_signals("let abi = \"extern \\\"C\\\"\";"), NONE);
        assert_eq!(source_signals("call!(my_extern \"C\");"), NONE);
    }

    #[test]
    fn extern_abi_string_counts_across_whitespace_and_line_breaks() {
        for ffi in [
            "extern \"C\" fn f() {}",
            "extern \"C-unwind\" fn f() {}",
            "unsafe extern \"C\" { fn f(); }",
            "extern  \"C\" fn f() {}",
            "extern\t\"C-unwind\" fn f() {}",
            "extern\n\"C\" fn f() {}",
            "extern\r\n    \"C\" fn f() {}",
            "extern crate a;\nextern\n\"C\" fn f() {}",
        ] {
            assert_signal(ffi, Signal::Ffi);
        }
        for not_ffi in [
            "extern crate a;",
            "my_extern \"C\"",
            "extern_fn \"C\"",
            "extern \"Rust\" fn f() {}",
        ] {
            assert_no_signal(not_ffi, Signal::Ffi);
        }
    }

    #[test]
    fn extern_abi_string_counts_after_a_comment() {
        for text in [
            "extern /* abi */ \"C\" fn f() {}",
            "extern /* \"C\" */ \"C-unwind\" fn f() {}",
            "extern // abi\n\"C\" fn f() {}",
            "extern /* a */\n/* b */ \"C\" fn f() {}",
        ] {
            assert_eq!(source_signals(text), [Signal::Ffi], "text: {text:?}");
        }
        assert_eq!(
            source_signals("pub unsafe extern /* abi */ \"C\" fn f() {}"),
            [Signal::UnsafeCode, Signal::Ffi]
        );
        assert_eq!(source_signals("extern /* \"C\" */ crate a;"), NONE);
    }

    #[test]
    fn repr_c_counts_only_in_code() {
        assert_eq!(source_signals("// #[repr(C)]\nstruct Pair;"), NONE);
        assert_eq!(
            source_signals("/// Use `#[repr(C)]` here.\nstruct Pair;"),
            NONE
        );
        assert_eq!(
            source_signals("const DOC: &str = \"#[repr(u8, C)]\";"),
            NONE
        );
        assert_eq!(
            source_signals("// repr(\n#[repr(u8, /* C */ C)]\nenum Tag { A }"),
            [Signal::Ffi]
        );
    }

    #[test]
    fn unicode_identifiers_do_not_form_keyword_boundaries() {
        // `unsafe`
        assert_no_signal("éunsafe { *ptr }", Signal::UnsafeCode);
        assert_no_signal("unsafeé { *ptr }", Signal::UnsafeCode);
        assert_signal("unsafe { café(); }", Signal::UnsafeCode);
        // `extern`
        assert_no_signal("éextern \"C\" fn f() {}", Signal::Ffi);
        assert_no_signal("externé \"C\" fn f() {}", Signal::Ffi);
        assert_signal("extern \"C\" fn café_é() {}", Signal::Ffi);
        // `static` and `mut`
        assert_no_signal("éstatic mut X: u8 = 0;", Signal::Statics);
        assert_no_signal("staticé mut X: u8 = 0;", Signal::Statics);
        assert_no_signal("static émut X: u8 = 0;", Signal::Statics);
        assert_no_signal("static muté X: u8 = 0;", Signal::Statics);
        assert_no_signal("fn f(x: &'staticé mut u8) {}", Signal::Statics);
        assert_signal("static mut Xé: u8 = 0;", Signal::Statics);
        assert_signal("éstaticé();\nstatic mut X: u8 = 0;", Signal::Statics);
        // 3- and 4-byte UTF-8 characters (CJK and non-BMP letter)
        assert_no_signal("漢unsafe { *ptr }", Signal::UnsafeCode);
        assert_no_signal("unsafe𐐀 { *ptr }", Signal::UnsafeCode);
        assert_no_signal("static 漢mut X: u8 = 0;", Signal::Statics);
        assert_eq!(source_signals(r##"m!(ér#"a\"#; unsafe {})"##), NONE);
        assert_eq!(source_signals(r##"m!(ébr#"a\"#; unsafe {})"##), NONE);
        assert_eq!(source_signals(r##"m!(écr#"a\"#; unsafe {})"##), NONE);
        assert_eq!(
            source_signals("static /* é */ mut X: u8 = 0;"),
            [Signal::Statics]
        );
        assert_no_signal("fn f(x: &'static mut u8) {}", Signal::Statics);
        // `repr`
        assert_no_signal("#[érepr(C)]\nstruct X;", Signal::Ffi);
        assert_no_signal("#[repré(C)]\nstruct X;", Signal::Ffi);
        assert_signal("#[repr(C)]\nstruct É;", Signal::Ffi);
        // `.await`
        assert_no_signal("let x = fut.awaité;", Signal::Async);
        assert_no_signal("let x = fut.await_;", Signal::Async);
        assert_signal("let x = é.await;", Signal::Async);
        // `unwrap(` and `expect(`
        assert_no_signal("let x = éunwrap();", Signal::Panic);
        assert_no_signal("let x = unwrapé();", Signal::Panic);
        assert_no_signal("let x = éexpect(\"x\");", Signal::Panic);
        assert_no_signal("let x = expecté(\"x\");", Signal::Panic);
        assert_signal("let x = résultat.expect(\"x\");", Signal::Panic);
    }

    #[test]
    fn unicode_adjacent_keywords_in_source_signals_stay_quiet() {
        assert_eq!(source_signals("éunsafe { café(); }"), NONE);
        assert_eq!(source_signals("let caféextern = \"C\";"), NONE);
        assert_eq!(source_signals("éextern \"C\" fn f() {}"), NONE);
        assert_eq!(source_signals("éstatic mut X: u8 = 0;"), NONE);
        assert_eq!(source_signals("#[érepr(C)]\nstruct X;"), NONE);
        assert_eq!(source_signals("let x = fut.awaité;"), NONE);
        assert_eq!(source_signals("let x = éunwrap();"), NONE);
        assert_eq!(source_signals("let x = éexpect(\"x\");"), NONE);
    }

    #[test]
    fn unicode_comments_and_literals_stay_blank_without_shifting_tokens() {
        assert_eq!(source_signals("// café unsafe {}\nfn f() {}"), NONE);
        assert_eq!(source_signals("/* café unsafe {} */ let x = 1;"), NONE);
        assert_eq!(source_signals("/// éstatic mut X\nfn f() {}"), NONE);
        assert_eq!(source_signals("let x = \"éunsafe { éstatic mut }\";"), NONE);
        assert_eq!(source_signals("let x = b\"café unsafe {}\";"), NONE);
        assert_eq!(source_signals("let x = r#\"café unsafe {}\"#;"), NONE);
        assert_eq!(
            source_signals("let x = br#\"é extern \\\"C\\\" static mut\"#;"),
            NONE
        );
        assert_eq!(source_signals("let x = cr#\"é unwrap() .await\"#;"), NONE);
        assert_eq!(
            source_signals("let q = 'é'; unsafe {}"),
            [Signal::UnsafeCode]
        );
        assert_eq!(
            source_signals("let café = r#\"é\"#; /* é */ unsafe {}"),
            [Signal::UnsafeCode]
        );
        assert_eq!(
            source_signals("let café = \"é\"; // é unsafe\nunsafe extern \"C\" fn é_fn() {}"),
            [Signal::UnsafeCode, Signal::Ffi]
        );
    }

    #[test]
    fn every_rule_target_exists_in_the_corpus() {
        let corpus = corpus();
        for rule in RULES {
            assert!(!rule.targets.is_empty(), "{:?} has no targets", rule.signal);
            for target in rule.targets {
                match target {
                    Target::Guideline(id) => {
                        assert!(
                            corpus.guideline(id).is_some(),
                            "missing guideline id {id} for {:?}",
                            rule.signal
                        );
                    }
                    Target::Section(slug) => {
                        assert!(
                            corpus.section_by_slug(slug).is_some(),
                            "missing section slug {slug} for {:?}",
                            rule.signal
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn rule_table_has_one_rule_per_signal_and_nonempty_reasons() {
        let mut seen = HashSet::new();
        for rule in RULES {
            assert!(
                seen.insert(rule.signal),
                "duplicate rule for {:?}",
                rule.signal
            );
            assert_ne!(rule.reason.trim(), "");
            assert!(!rule.reason.contains('\n'), "reason is not one line");
        }
    }

    #[test]
    fn signal_set_has_one_distinct_bit_per_signal_and_lists_every_rule() {
        let mut bits = HashSet::new();
        for signal in SignalSet::ALL {
            assert!(
                bits.insert(SignalSet::bit(signal)),
                "duplicate bit for {signal:?}"
            );
        }
        assert_eq!(bits.len(), SignalSet::ALL.len());
        for rule in RULES {
            assert!(
                SignalSet::ALL.contains(&rule.signal),
                "rule signal {:?} missing from SignalSet::ALL",
                rule.signal
            );
        }
    }
}
