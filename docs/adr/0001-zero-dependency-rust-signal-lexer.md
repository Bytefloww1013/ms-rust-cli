---
description: Record why route::signals uses a small zero-dependency Rust token iterator instead of syn or rustc_lexer
---

# 0001 — Zero-dependency Rust token scanner for route signals

`msrust route` scans up to 2,000 Rust source files per repository solely to detect seven static signals (`unsafe`, FFI, `macro_rules!`, `async`/`.await`, panics/unwraps, mutable/thread-local statics, and test attributes). We use a small private token iterator in `src/route/signals.rs` rather than adding `syn`, `proc-macro2`, or `rustc_lexer`, keeping compile times fast, dependency count minimal, and tolerant of incomplete or syntactically invalid files.

## Considered Options

- **`syn` / `proc-macro2`**: full AST parsing, rejected because it adds heavy compile-time dependencies and rejects incomplete or macro-heavy snippets that a routing scanner should still inspect.
- **`rustc_lexer`**: accurate Rust lexing, rejected because it is an internal compiler crate with unstable releases and still requires mapping raw token kinds onto our seven signal rules.
