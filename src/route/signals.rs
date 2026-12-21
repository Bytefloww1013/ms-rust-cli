//! Pure signal detectors over Rust source and `Cargo.toml` text.

use std::ops::Range;

use toml::{Table, Value};

use super::rules::Signal;

/// Facts read from one parsed `Cargo.toml` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Manifest {
    /// The manifest has a `[package]` table.
    pub(crate) has_package: bool,
    /// The manifest has a `[lib]` table.
    pub(crate) has_lib_table: bool,
    /// The manifest has a `[[bin]]` table.
    pub(crate) has_bin_table: bool,
    /// Signals declared directly in the manifest text.
    pub(crate) signals: Vec<Signal>,
}

/// Return every source signal present in the code of Rust source text.
///
/// Every check reads the output of [`blank_comments_and_literals`], so words
/// in comments and literals never count as code.
pub(crate) fn source_signals(text: &str) -> Vec<Signal> {
    let code = blank_comments_and_literals(text);
    let text = code.as_str();
    let mut signals = Vec::new();
    if has_unsafe(text) {
        signals.push(Signal::UnsafeCode);
    }
    if has_ffi(text) {
        signals.push(Signal::Ffi);
    }
    if has_macro_rules(text) {
        signals.push(Signal::MacroRules);
    }
    if has_async(text) {
        signals.push(Signal::Async);
    }
    if has_panic(text) {
        signals.push(Signal::Panic);
    }
    if has_statics(text) {
        signals.push(Signal::Statics);
    }
    if has_test_attribute(text) {
        signals.push(Signal::TestAttribute);
    }
    signals
}

/// Return Rust source with comments and the contents of literals blanked out.
///
/// Each blanked byte becomes a space and each newline stays, so tokens never
/// merge. Quotes and literal prefixes stay. A string right after the `extern`
/// keyword stays whole, so the ABI name in `extern "C"` still reads as code.
fn blank_comments_and_literals(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut code = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        let rest = &bytes[index..];
        index = if rest.starts_with(b"//") {
            let end = line_end(bytes, index);
            push_blank(&mut code, &bytes[index..end]);
            end
        } else if rest.starts_with(b"/*") {
            let end = block_comment_end(bytes, index);
            push_blank(&mut code, &bytes[index..end]);
            end
        } else if rest[0] == b'"' {
            let (content_end, end) = quoted_literal_end(bytes, index);
            if follows_extern_keyword(&code) {
                code.push_str(&text[index..end]);
            } else {
                push_literal(&mut code, text, index, index + 1..content_end, end);
            }
            end
        } else if rest[0] == b'\'' {
            if let Some(close) = char_literal_close(text, index) {
                push_literal(&mut code, text, index, index + 1..close, close + 1);
                close + 1
            } else {
                code.push('\'');
                index + 1
            }
        } else if is_ident_byte(rest[0]) {
            let word_end = index + rest.iter().take_while(|&&byte| is_ident_byte(byte)).count();
            code.push_str(&text[index..word_end]);
            if let Some((content, end)) = raw_string_bounds(text, index, word_end) {
                push_literal(&mut code, text, word_end, content, end);
                end
            } else {
                word_end
            }
        } else {
            let end = rest[1..]
                .iter()
                .position(|&byte| matches!(byte, b'/' | b'"' | b'\'') || is_ident_byte(byte))
                .map_or(bytes.len(), |offset| index + 1 + offset);
            code.push_str(&text[index..end]);
            end
        };
    }
    code
}

/// Push the literal from `start` to `end` with its `content` blanked and its delimiters kept.
fn push_literal(code: &mut String, text: &str, start: usize, content: Range<usize>, end: usize) {
    code.push_str(&text[start..content.start]);
    push_blank(code, &text.as_bytes()[content.clone()]);
    code.push_str(&text[content.end..end]);
}

/// Push one space for each byte of `bytes`, keeping newlines.
fn push_blank(code: &mut String, bytes: &[u8]) {
    code.extend(
        bytes
            .iter()
            .map(|&byte| if byte == b'\n' { '\n' } else { ' ' }),
    );
}

/// Return the index of the newline that ends the line holding `start`, or the text length.
fn line_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(bytes.len(), |offset| start + offset)
}

/// Return the index just past the block comment opened at `start`, counting nested comments.
///
/// An unterminated comment runs to the end of the text.
fn block_comment_end(bytes: &[u8], start: usize) -> usize {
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

/// Return where the contents and the whole of the string opened at `open` end.
///
/// A backslash escapes the next byte. An unterminated string runs to the end of the text.
fn quoted_literal_end(bytes: &[u8], open: usize) -> (usize, usize) {
    let mut index = open + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'"' => return (index, index + 1),
            _ => index += 1,
        }
    }
    (bytes.len(), bytes.len())
}

/// Return the closing quote of the char literal opened at `open`, or `None` for a lifetime or label.
///
/// As in the Rust lexer, a quote starts a char literal when an escape follows
/// it or when the character after next is a quote: `'a'` is a char and `'a` is
/// a lifetime. After an escape, the search for the closing quote stops at the
/// end of the line.
fn char_literal_close(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let close = if bytes.get(open + 1) == Some(&b'\\') {
        let escaped_end = open + 3;
        escaped_end
            + bytes
                .get(escaped_end..)?
                .iter()
                .position(|&byte| byte == b'\'' || byte == b'\n')?
    } else {
        open + 1 + text[open + 1..].chars().next()?.len_utf8()
    };
    (bytes.get(close) == Some(&b'\'')).then_some(close)
}

/// Return the contents and end of a raw string whose prefix is `text[start..word_end]`.
///
/// The prefix is `r`, `br` or `cr`, then any number of `#` and a quote. The
/// string ends at the first quote followed by as many `#`. Anything else, such
/// as the raw identifier `r#type`, returns `None`.
fn raw_string_bounds(text: &str, start: usize, word_end: usize) -> Option<(Range<usize>, usize)> {
    if text[..start].chars().next_back().is_some_and(is_ident_char)
        || !matches!(&text[start..word_end], "r" | "br" | "cr")
    {
        return None;
    }
    let bytes = text.as_bytes();
    let hashes = bytes[word_end..]
        .iter()
        .take_while(|&&byte| byte == b'#')
        .count();
    let quote = word_end + hashes;
    if bytes.get(quote) != Some(&b'"') {
        return None;
    }
    let content_start = quote + 1;
    let closing = format!("\"{}", "#".repeat(hashes));
    Some(match text[content_start..].find(&closing) {
        Some(offset) => {
            let content_end = content_start + offset;
            (content_start..content_end, content_end + closing.len())
        }
        None => (content_start..text.len(), text.len()),
    })
}

/// Return `true` when the code pushed so far ends with the `extern` keyword.
fn follows_extern_keyword(code: &str) -> bool {
    code.trim_end()
        .strip_suffix("extern")
        .is_some_and(|before| {
            before
                .chars()
                .next_back()
                .is_none_or(|ch| !is_ident_char(ch))
        })
}

/// One parsed `Cargo.toml`: its TOML table and the manifest facts read from it.
#[derive(Debug)]
pub(crate) struct ParsedManifest {
    /// The manifest parsed as a TOML table.
    pub(crate) table: Table,
    /// Target tables and signals read from `table`.
    pub(crate) manifest: Manifest,
}

/// Parse `Cargo.toml` text into its TOML table and manifest facts.
///
/// The `toml` crate parses the text, so dotted keys and inline tables count
/// like table headers, and text inside a string never counts. Text that is
/// not valid TOML returns the TOML error. Cargo refuses to build such a
/// manifest, so its text says nothing reliable about the package.
///
/// # Errors
///
/// Returns the `toml` parse error when `text` is not valid TOML.
pub(crate) fn parse_manifest(text: &str) -> Result<ParsedManifest, toml::de::Error> {
    let table = toml::from_str::<Table>(text)?;
    let package = table.get("package").and_then(Value::as_table);
    let lib = table.get("lib").and_then(Value::as_table);
    let mut signals = Vec::new();
    let package_name = package
        .and_then(|package| package.get("name"))
        .and_then(Value::as_str);
    if package_name.is_some_and(|name| name.ends_with("-sys")) {
        signals.push(Signal::SysCrate);
    }
    // `proc_macro` is the older spelling, which Cargo reads before the 2024
    // edition. Cargo also accepts a `proc-macro` element in `crate-type` (or
    // its underscore spelling) inside `[lib]`.
    let proc_macro = lib
        .and_then(|lib| lib.get("proc-macro").or_else(|| lib.get("proc_macro")))
        .and_then(Value::as_bool)
        == Some(true);
    let proc_macro_crate_type = lib.is_some_and(|lib| {
        ["crate-type", "crate_type"].into_iter().any(|key| {
            lib.get(key)
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("proc-macro")))
        })
    });
    if proc_macro || proc_macro_crate_type {
        signals.push(Signal::ProcMacro);
    }
    if table.get("features").is_some_and(Value::is_table) {
        signals.push(Signal::Features);
    }
    if table.get("workspace").is_some_and(Value::is_table) {
        signals.push(Signal::Workspace);
    }
    let bins = table.get("bin").and_then(Value::as_array);
    let manifest = Manifest {
        has_package: package.is_some(),
        has_lib_table: lib.is_some(),
        has_bin_table: bins.is_some_and(|bins| bins.iter().any(Value::is_table)),
        signals,
    };
    Ok(ParsedManifest { table, manifest })
}

/// Return `true` when source has an `unsafe` block or function.
pub(crate) fn has_unsafe(text: &str) -> bool {
    keyword_spans(text, "unsafe").any(|span| {
        let rest = text[span.end..].trim_start();
        rest.starts_with('{')
            || starts_with_keyword(rest, "fn")
            || starts_with_keyword(rest, "extern")
            || starts_with_keyword(rest, "impl")
            || starts_with_keyword(rest, "trait")
    })
}

/// Return `true` when source crosses an FFI boundary.
pub(crate) fn has_ffi(text: &str) -> bool {
    has_c_abi_extern(text) || text.contains("no_mangle") || has_repr_c(text)
}

/// Return `true` when the `extern` keyword names the `"C"` or `"C-unwind"` ABI.
///
/// Whitespace, line breaks and blanked comments may sit between the keyword and the string.
fn has_c_abi_extern(text: &str) -> bool {
    keyword_spans(text, "extern").any(|span| {
        let rest = text[span.end..].trim_start();
        rest.starts_with("\"C\"") || rest.starts_with("\"C-unwind\"")
    })
}

/// Return `true` when a closed `repr(...)` list names `C` at any top-level position.
///
/// One left-to-right pass keeps a stack with one entry per open `(`, so an
/// unclosed `repr(` needs no rescan and a `C` inside a nested list does not count.
fn has_repr_c(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut open: Vec<Option<ReprList>> = Vec::new();
    for (index, &byte) in bytes.iter().enumerate() {
        match byte {
            b'(' => open.push(opens_repr_list(text, index).then_some(ReprList {
                item_start: index + 1,
                names_c: false,
            })),
            b',' => {
                if let Some(Some(list)) = open.last_mut() {
                    list.names_c |= text[list.item_start..index].trim() == "C";
                    list.item_start = index + 1;
                }
            }
            b')' => {
                if let Some(Some(list)) = open.pop()
                    && (list.names_c || text[list.item_start..index].trim() == "C")
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// An open `repr(` list while [`has_repr_c`] scans.
struct ReprList {
    /// Byte offset where the current top-level item starts.
    item_start: usize,
    /// An earlier top-level item is exactly `C`.
    names_c: bool,
}

/// Return `true` when the `(` at `paren` follows `repr` with no identifier character before it.
fn opens_repr_list(text: &str, paren: usize) -> bool {
    const KEYWORD: &str = "repr";
    let Some(start) = paren.checked_sub(KEYWORD.len()) else {
        return false;
    };
    text.get(start..paren) == Some(KEYWORD)
        && text[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_ident_char(ch))
}

/// Return `true` when source defines a `macro_rules!` macro.
pub(crate) fn has_macro_rules(text: &str) -> bool {
    text.contains("macro_rules!")
}

/// Return `true` when source declares an async function or awaits.
pub(crate) fn has_async(text: &str) -> bool {
    text.contains("async fn") || contains_not_followed_by_ident(text, ".await")
}

/// Return `true` when source panics or unwraps.
pub(crate) fn has_panic(text: &str) -> bool {
    text.contains("panic!")
        || contains_not_preceded_by_ident(text, "unwrap(")
        || contains_not_preceded_by_ident(text, "expect(")
}

/// Return `true` when source uses static or thread-local state.
pub(crate) fn has_statics(text: &str) -> bool {
    has_static_mut_item(text) || text.contains("thread_local!") || text.contains("lazy_static!")
}

/// Return `true` when the `static` keyword is followed by the `mut` keyword.
///
/// Whitespace, line breaks and blanked comments may sit between the two
/// keywords. The lifetime `'static` does not count, so `&'static mut u8`
/// declares no static.
fn has_static_mut_item(text: &str) -> bool {
    keyword_spans(text, "static").any(|span| {
        let is_lifetime = span.start > 0 && text.as_bytes()[span.start - 1] == b'\'';
        !is_lifetime && starts_with_keyword(text[span.end..].trim_start(), "mut")
    })
}

/// Return the byte range of each occurrence of `keyword` in `text` that is a whole word.
fn keyword_spans(text: &str, keyword: &str) -> impl Iterator<Item = Range<usize>> {
    text.match_indices(keyword).filter_map(move |(start, _)| {
        let end = start + keyword.len();
        let before_ok = text[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_ident_char(ch));
        let after_ok = text[end..]
            .chars()
            .next()
            .is_none_or(|ch| !is_ident_char(ch));
        (before_ok && after_ok).then_some(start..end)
    })
}

/// Return `true` when source uses a test attribute.
pub(crate) fn has_test_attribute(text: &str) -> bool {
    text.contains("#[cfg(test)]") || text.contains("#[test]")
}

/// Return `true` when `byte` can be part of an ASCII identifier word.
fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Return `true` when `ch` can be part of a Rust identifier.
fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Return `true` when `needle` occurs without a following identifier character.
fn contains_not_followed_by_ident(text: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(offset) = text[start..].find(needle) {
        let end = start + offset + needle.len();
        if text[end..]
            .chars()
            .next()
            .is_none_or(|ch| !is_ident_char(ch))
        {
            return true;
        }
        start = end;
    }
    false
}

/// Return `true` when `needle` occurs without a preceding identifier character.
fn contains_not_preceded_by_ident(text: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(offset) = text[start..].find(needle) {
        let index = start + offset;
        if text[..index]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_ident_char(ch))
        {
            return true;
        }
        start = index + needle.len();
    }
    false
}

/// Return `true` when `rest` starts with `keyword` as a whole word.
fn starts_with_keyword(rest: &str, keyword: &str) -> bool {
    let Some(tail) = rest.strip_prefix(keyword) else {
        return false;
    };
    tail.chars().next().is_none_or(|ch| !is_ident_char(ch))
}

#[cfg(test)]
mod tests {
    use super::{
        Manifest, has_async, has_ffi, has_macro_rules, has_panic, has_statics, has_test_attribute,
        has_unsafe, parse_manifest, source_signals,
    };
    use crate::route::rules::Signal;

    /// Parse a valid manifest in a test.
    fn parsed_manifest(text: &str) -> Manifest {
        parse_manifest(text)
            .expect("test manifest is valid TOML")
            .manifest
    }

    #[test]
    fn detects_unsafe_blocks_and_functions() {
        assert!(has_unsafe("unsafe { *ptr }"));
        assert!(has_unsafe("pub unsafe fn call() {}"));
        assert!(has_unsafe("unsafe extern \"C\" fn call() {}"));
        assert!(has_unsafe("unsafe impl Send for Thing {}"));
        assert!(has_unsafe("unsafe trait Marker {}"));
        assert!(has_unsafe("unsafe\nfn call() {}"));
        assert!(has_unsafe("unsafe\n  {\n    *ptr = 1;\n  }"));
        assert!(!has_unsafe("fn safe() {}"));
        assert!(!has_unsafe("#[forbid(unsafe_code)]"));
        assert!(!has_unsafe("let unsafe_value = 1;"));
        assert!(!has_unsafe("let my_unsafe = 1;"));
        assert!(!has_unsafe("unsafe_code!();"));
        assert!(!has_unsafe("unsafe()"));
        assert!(!has_unsafe("unsafe"));
    }

    #[test]
    fn detects_ffi_markers() {
        assert!(has_ffi("extern \"C\" fn call() {}"));
        assert!(has_ffi("extern \"C-unwind\" fn call() {}"));
        assert!(has_ffi("#[no_mangle]\npub fn call() {}"));
        assert!(has_ffi(
            "#[unsafe(no_mangle)]\npub extern \"C\" fn call() {}"
        ));
        assert!(has_ffi("#[repr(C)]\npub struct Pair { a: u8, b: u8 }"));
        assert!(has_ffi(
            "#[repr(C, packed)]\npub struct Packed { a: u8, b: u32 }"
        ));
        assert!(has_ffi("#[repr(C, u8)]\npub enum Tag { A, B }"));
        assert!(!has_ffi("#[repr(Rust)]\nstruct Hidden;"));
        assert!(has_ffi("#[repr(u8, C)]\npub enum Tag { A, B }"));
        assert!(has_ffi(
            "#[repr(align(8), C)]\npub struct Aligned { a: u8 }"
        ));
    }

    #[test]
    fn detects_repr_c_in_multiline_list_and_after_unclosed_repr() {
        assert!(has_ffi(
            "#[repr(\n    u8,\n    C,\n)]\npub enum Tag { A, B }"
        ));
        assert!(has_ffi("// repr(\n#[repr(u8, C)]\npub enum Tag { A, B }"));
        assert!(has_ffi(
            "// repr( repr(\n#[repr(align(8), C)]\npub struct Aligned { a: u8 }"
        ));
        assert!(!has_ffi("#[repr(u8, C2)]\npub enum Tag { A, B }"));
        assert!(!has_ffi("#[repr(C,"));
        assert!(!has_ffi("// repr(\nenum Tag { A,\nC,\n}"));
    }

    #[test]
    fn ignores_repr_inside_identifiers_and_c_inside_nested_lists() {
        assert!(!has_ffi("// my_repr(u8, C)\nfn call() {}"));
        assert!(!has_ffi("let value = Myrepr(C);"));
        assert!(!has_ffi("#[repr(foo(a, C, b))]\nstruct Wrapped;"));
        assert!(!has_ffi("#[repr(align(C), u8)]\nstruct Wrapped;"));
    }

    #[test]
    fn detects_macro_rules() {
        assert!(has_macro_rules("macro_rules! make { () => {}; }"));
        assert!(!has_macro_rules("fn make() {}"));
    }

    #[test]
    fn detects_async_functions_and_awaits() {
        assert!(has_async("async fn run() {}"));
        assert!(has_async("let value = fetch().await"));
        assert!(has_async("let value = fetch().await;"));
        assert!(has_async("let value = fetch().await?;"));
        assert!(has_async("let _ = foo.await_result; foo.await;"));
        assert!(!has_async("let _ = foo.await_result;"));
        assert!(!has_async("fn run() {}"));
    }

    #[test]
    fn detects_panic_and_unwrap_calls() {
        assert!(has_panic("panic!(\"boom\");"));
        assert!(has_panic("let value = option.unwrap();"));
        assert!(has_panic("let value = result.expect(\"value\");"));
        assert!(has_panic("fn my_unwrap(x: Option<i32>) { x.unwrap(); }"));
        assert!(!has_panic("fn my_unwrap(x: i32) {}"));
        assert!(!has_panic("fn my_expect(x: i32) {}"));
        assert!(!has_panic("fn safe() {}"));
    }

    #[test]
    fn detects_static_and_thread_local_state() {
        assert!(has_statics("static mut COUNT: u32 = 0;"));
        assert!(has_statics(
            "thread_local! { static NAME: Cell<u8> = Cell::new(0); }"
        ));
        assert!(has_statics(
            "lazy_static! { static ref NAME: String = String::new(); }"
        ));
        assert!(!has_statics("const LIMIT: usize = 4;"));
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
            assert!(has_statics(declared), "declared: {declared:?}");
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
            assert!(!has_statics(not_declared), "not declared: {not_declared:?}");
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
        assert!(has_test_attribute("#[cfg(test)]\nmod tests {}"));
        assert!(has_test_attribute("#[test]\nfn works() {}"));
        assert!(!has_test_attribute("fn works() {}"));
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

    /// No signal at all.
    const NONE: [Signal; 0] = [];

    /// Every signal word, written as it reads in code.
    const SIGNAL_WORDS: &str = "unsafe { } extern \"C\" extern \"C-unwind\" #[no_mangle] \
        #[repr(C)] macro_rules! async fn x.await panic!() x.unwrap() static mut thread_local! \
        #[cfg(test)] #[test]";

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
            assert!(has_ffi(ffi), "ffi: {ffi:?}");
        }
        for not_ffi in [
            "extern crate a;",
            "my_extern \"C\"",
            "extern_fn \"C\"",
            "extern \"Rust\" fn f() {}",
        ] {
            assert!(!has_ffi(not_ffi), "not ffi: {not_ffi:?}");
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
        assert!(!has_unsafe("éunsafe { *ptr }"));
        assert!(!has_unsafe("unsafeé { *ptr }"));
        assert!(has_unsafe("unsafe { café(); }"));
        // `extern`
        assert!(!has_ffi("éextern \"C\" fn f() {}"));
        assert!(!has_ffi("externé \"C\" fn f() {}"));
        assert!(has_ffi("extern \"C\" fn café_é() {}"));
        // `static` and `mut`
        assert!(!has_statics("éstatic mut X: u8 = 0;"));
        assert!(!has_statics("staticé mut X: u8 = 0;"));
        assert!(!has_statics("static émut X: u8 = 0;"));
        assert!(!has_statics("static muté X: u8 = 0;"));
        assert!(!has_statics("fn f(x: &'staticé mut u8) {}"));
        assert!(has_statics("static mut Xé: u8 = 0;"));
        assert!(has_statics("éstaticé();\nstatic mut X: u8 = 0;"));
        // 3- and 4-byte UTF-8 characters (CJK and non-BMP letter)
        assert!(!has_unsafe("漢unsafe { *ptr }"));
        assert!(!has_unsafe("unsafe𐐀 { *ptr }"));
        assert!(!has_statics("static 漢mut X: u8 = 0;"));
        assert_eq!(source_signals(r##"m!(ér#"a\"#; unsafe {})"##), NONE);
        assert_eq!(source_signals(r##"m!(ébr#"a\"#; unsafe {})"##), NONE);
        assert_eq!(source_signals(r##"m!(écr#"a\"#; unsafe {})"##), NONE);
        assert_eq!(
            source_signals("static /* é */ mut X: u8 = 0;"),
            [Signal::Statics]
        );
        assert!(!has_statics("fn f(x: &'static mut u8) {}"));
        // `repr`
        assert!(!has_ffi("#[érepr(C)]\nstruct X;"));
        assert!(!has_ffi("#[repré(C)]\nstruct X;"));
        assert!(has_ffi("#[repr(C)]\nstruct É;"));
        // `.await`
        assert!(!has_async("let x = fut.awaité;"));
        assert!(!has_async("let x = fut.await_;"));
        assert!(has_async("let x = é.await;"));
        // `unwrap(` and `expect(`
        assert!(!has_panic("let x = éunwrap();"));
        assert!(!has_panic("let x = unwrapé();"));
        assert!(!has_panic("let x = éexpect(\"x\");"));
        assert!(!has_panic("let x = expecté(\"x\");"));
        assert!(has_panic("let x = résultat.expect(\"x\");"));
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
    fn parses_manifest_tables_and_proc_macro() {
        let manifest = parsed_manifest(
            "\
[package]
name = \"fixture-sys\"
version = \"0.1.0\"

[lib]
proc-macro = true

[features]
default = []

[workspace]
members = []
",
        );
        assert!(manifest.has_package);
        assert!(manifest.has_lib_table);
        assert!(!manifest.has_bin_table);
        assert_eq!(
            manifest.signals,
            [
                Signal::SysCrate,
                Signal::ProcMacro,
                Signal::Features,
                Signal::Workspace,
            ]
        );
    }

    #[test]
    fn parses_binary_sections_and_ignores_comments() {
        let manifest = parsed_manifest(
            "\
# [features]
[package]
name = \"fixture-bin\"

[[bin]]
name = \"fixture-bin\"
path = \"src/main.rs\"
",
        );
        assert_eq!(
            manifest,
            Manifest {
                has_package: true,
                has_lib_table: false,
                has_bin_table: true,
                signals: Vec::new(),
            }
        );
        assert!(
            !parsed_manifest("[lib]\nproc-macro = false\n")
                .signals
                .contains(&Signal::ProcMacro)
        );
    }

    #[test]
    fn ignores_proc_macro_outside_lib_section() {
        let manifest = parsed_manifest(
            "\
[package]
name = \"not-a-macro\"

[package.metadata]
proc-macro = true
",
        );
        assert!(!manifest.has_lib_table);
        assert!(!manifest.signals.contains(&Signal::ProcMacro));
    }

    #[test]
    fn ignores_a_workspace_header_inside_a_multi_line_string() {
        let manifest = parsed_manifest(
            "\
[package]
name = \"in-string\"
description = \"\"\"
[workspace]
[features]
\"\"\"
",
        );
        assert_eq!(
            manifest,
            Manifest {
                has_package: true,
                has_lib_table: false,
                has_bin_table: false,
                signals: Vec::new(),
            }
        );
    }

    #[test]
    fn reads_dotted_keys_like_headers() {
        let manifest = parsed_manifest(
            "\
package.name = \"foo-sys\"
lib.proc-macro = true
features.default = []
workspace.members = [\"a\"]
",
        );
        assert_eq!(
            manifest,
            Manifest {
                has_package: true,
                has_lib_table: true,
                has_bin_table: false,
                signals: vec![
                    Signal::SysCrate,
                    Signal::ProcMacro,
                    Signal::Features,
                    Signal::Workspace,
                ],
            }
        );
    }

    #[test]
    fn reads_inline_tables_like_headers() {
        let manifest = parsed_manifest(
            "\
package = { name = \"foo-sys\" }
lib = { proc-macro = true }
bin = [{ name = \"tool\", path = \"src/tool.rs\" }]
features = { default = [] }
workspace = { members = [\"a\"] }
",
        );
        assert_eq!(
            manifest,
            Manifest {
                has_package: true,
                has_lib_table: true,
                has_bin_table: true,
                signals: vec![
                    Signal::SysCrate,
                    Signal::ProcMacro,
                    Signal::Features,
                    Signal::Workspace,
                ],
            }
        );
    }

    #[test]
    fn reads_the_older_proc_macro_spelling() {
        let manifest = parsed_manifest("[lib]\nproc_macro = true\n");
        assert_eq!(manifest.signals, [Signal::ProcMacro]);
        assert!(
            !parsed_manifest("[lib]\nproc_macro = false\n")
                .signals
                .contains(&Signal::ProcMacro)
        );
    }

    #[test]
    fn detects_proc_macro_in_crate_type_arrays() {
        for text in [
            "[lib]\ncrate-type = [\"proc-macro\"]\n",
            "[lib]\ncrate_type = [\"proc-macro\"]\n",
            "[lib]\ncrate-type = [\"cdylib\", \"proc-macro\"]\n",
            "[lib]\ncrate_type = [\"rlib\", \"proc-macro\"]\n",
            "lib.crate-type = [\"proc-macro\"]\n",
            "lib = { crate-type = [\"proc-macro\"] }\n",
        ] {
            let manifest = parsed_manifest(text);
            assert_eq!(manifest.signals, [Signal::ProcMacro], "{text}");
            assert!(manifest.has_lib_table, "{text}");
        }
    }

    #[test]
    fn ignores_non_proc_macro_crate_type_values() {
        for text in [
            "[lib]\ncrate-type = [\"lib\"]\n",
            "[lib]\ncrate-type = [\"rlib\", \"cdylib\"]\n",
            "[lib]\ncrate-type = [\"proc_macro\"]\n",
            "[lib]\ncrate-type = [\"proc-macro2\"]\n",
            "[lib]\ncrate-type = [1, true]\n",
            "[lib]\ncrate-type = \"proc-macro\"\n",
            "[lib]\ncrate_type = \"proc-macro\"\n",
            "[lib]\ncrate-type = true\n",
        ] {
            let manifest = parsed_manifest(text);
            assert!(!manifest.signals.contains(&Signal::ProcMacro), "{text}");
        }
    }

    #[test]
    fn ignores_crate_type_outside_lib_section() {
        for text in [
            "[package]\nname = \"not-a-macro\"\ncrate-type = [\"proc-macro\"]\n",
            "[package]\nname = \"not-a-macro\"\ncrate_type = [\"proc-macro\"]\n",
            "[package.metadata]\ncrate-type = [\"proc-macro\"]\n",
            "crate-type = [\"proc-macro\"]\n",
            "[lib]\n[lib.metadata]\ncrate-type = [\"proc-macro\"]\n",
        ] {
            let manifest = parsed_manifest(text);
            assert!(!manifest.signals.contains(&Signal::ProcMacro), "{text}");
        }
    }

    #[test]
    fn proc_macro_entry_and_crate_type_emit_one_signal() {
        let manifest = parsed_manifest("[lib]\nproc-macro = true\ncrate-type = [\"proc-macro\"]\n");
        assert_eq!(manifest.signals, [Signal::ProcMacro]);
    }

    #[test]
    fn invalid_toml_returns_an_error() {
        for text in [
            "[package]\nname = \"broken-sys\"\n\n[features]\n\n[dependencies\n",
            "[package]\nname = \"twice-sys\"\n\n[package]\nversion = \"0.1.0\"\n",
        ] {
            let error = parse_manifest(text).expect_err("invalid TOML must fail");
            assert!(!error.message().is_empty(), "{text}");
        }
    }

    #[test]
    fn counts_a_workspace_sub_table_without_a_header_as_a_workspace() {
        for text in [
            "[workspace.metadata]\nx = 1\n",
            "[workspace.dependencies]\nfoo = \"1\"\n",
            "[workspace.package]\nversion = \"0.1.0\"\n",
            "[workspace.lints.clippy]\nall = \"warn\"\n",
        ] {
            assert_eq!(parsed_manifest(text).signals, [Signal::Workspace], "{text}");
        }
    }
}
