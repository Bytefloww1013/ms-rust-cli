//! Pure signal detectors over Rust source and `Cargo.toml` text.

use super::rules::Signal;

/// Facts parsed from one `Cargo.toml` file with line scans.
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

/// Return every source signal present in Rust source text.
pub(crate) fn source_signals(text: &str) -> Vec<Signal> {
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

/// Parse `Cargo.toml` text into target tables and manifest signals.
pub(crate) fn parse_manifest(text: &str) -> Manifest {
    let mut manifest = Manifest::default();
    let mut section = "";
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(inner) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            let name = inner.trim_matches(|ch| ch == '[' || ch == ']').trim();
            match name {
                "package" => manifest.has_package = true,
                "lib" => manifest.has_lib_table = true,
                "bin" => manifest.has_bin_table = true,
                "workspace" => push_unique(&mut manifest.signals, Signal::Workspace),
                "features" => push_unique(&mut manifest.signals, Signal::Features),
                _ => {}
            }
            section = name;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').trim_matches('\'');
        if section == "lib" && key == "proc-macro" && value == "true" {
            push_unique(&mut manifest.signals, Signal::ProcMacro);
        }
        if section == "package" && key == "name" && value.ends_with("-sys") {
            push_unique(&mut manifest.signals, Signal::SysCrate);
        }
    }
    manifest
}

/// Append `signal` when it is not already recorded.
fn push_unique(signals: &mut Vec<Signal>, signal: Signal) {
    if !signals.contains(&signal) {
        signals.push(signal);
    }
}

/// Return `true` when source has an `unsafe` block or function.
pub(crate) fn has_unsafe(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(offset) = text[start..].find("unsafe") {
        let index = start + offset;
        let end = index + "unsafe".len();
        let before_ok = index == 0 || !is_ident_byte(bytes[index - 1]);
        let after_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
        if before_ok && after_ok {
            let rest = text[end..].trim_start();
            if rest.starts_with('{')
                || starts_with_keyword(rest, "fn")
                || starts_with_keyword(rest, "extern")
                || starts_with_keyword(rest, "impl")
                || starts_with_keyword(rest, "trait")
            {
                return true;
            }
        }
        start = end;
    }
    false
}

/// Return `true` when source crosses an FFI boundary.
pub(crate) fn has_ffi(text: &str) -> bool {
    text.contains("extern \"C\"")
        || text.contains("extern \"C-unwind\"")
        || text.contains("no_mangle")
        || has_repr_c(text)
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
            b'(' => open.push(opens_repr_list(bytes, index).then_some(ReprList {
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

/// Return `true` when the `(` at `paren` follows `repr` with no identifier byte before it.
fn opens_repr_list(bytes: &[u8], paren: usize) -> bool {
    const KEYWORD: &[u8] = b"repr";
    let Some(start) = paren.checked_sub(KEYWORD.len()) else {
        return false;
    };
    &bytes[start..paren] == KEYWORD && (start == 0 || !is_ident_byte(bytes[start - 1]))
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
    text.contains("static mut") || text.contains("thread_local!") || text.contains("lazy_static!")
}

/// Return `true` when source uses a test attribute.
pub(crate) fn has_test_attribute(text: &str) -> bool {
    text.contains("#[cfg(test)]") || text.contains("#[test]")
}

/// Return `true` when `byte` can be part of an identifier.
fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Return `true` when `needle` occurs without a following identifier byte.
fn contains_not_followed_by_ident(text: &str, needle: &str) -> bool {
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(offset) = text[start..].find(needle) {
        let end = start + offset + needle.len();
        if end >= bytes.len() || !is_ident_byte(bytes[end]) {
            return true;
        }
        start = end;
    }
    false
}

/// Return `true` when `needle` occurs without a preceding identifier byte.
fn contains_not_preceded_by_ident(text: &str, needle: &str) -> bool {
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(offset) = text[start..].find(needle) {
        let index = start + offset;
        if index == 0 || !is_ident_byte(bytes[index - 1]) {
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
    tail.as_bytes()
        .first()
        .is_none_or(|&byte| !is_ident_byte(byte))
}

#[cfg(test)]
mod tests {
    use super::{
        Manifest, has_async, has_ffi, has_macro_rules, has_panic, has_statics, has_test_attribute,
        has_unsafe, parse_manifest, source_signals,
    };
    use crate::route::rules::Signal;

    #[test]
    fn detects_unsafe_blocks_and_functions() {
        assert!(has_unsafe("unsafe { *ptr }"));
        assert!(has_unsafe("pub unsafe fn call() {}"));
        assert!(has_unsafe("unsafe extern \"C\" fn call() {}"));
        assert!(has_unsafe("unsafe impl Send for Thing {}"));
        assert!(!has_unsafe("fn safe() {}"));
        assert!(!has_unsafe("#[forbid(unsafe_code)]"));
        assert!(!has_unsafe("let unsafe_value = 1;"));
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

    #[test]
    fn parses_manifest_tables_and_proc_macro() {
        let manifest = parse_manifest(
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
        let manifest = parse_manifest(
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
            !parse_manifest("[lib]\nproc-macro = false\n")
                .signals
                .contains(&Signal::ProcMacro)
        );
    }

    #[test]
    fn ignores_proc_macro_outside_lib_section() {
        let manifest = parse_manifest(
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
}
