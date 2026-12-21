---
description: Record that the msrust CLI contract is the stable seam rather than the internal Rust crate layout
---

# 0002 — CLI contract over Rust library stability

`ms-rust-cli` is distributed and documented strictly as the `msrust` command-line binary; its `[lib]` target exists to support internal integration tests and in-process execution. We treat the **CLI Contract** (flags, Markdown output, JSON schemas, stderr diagnostics, and exit codes) as the stable seam and allow internal Rust crate modules (`commands`, `output`, `route`, `search`) to be reshaped freely for depth and locality.

## Considered Options

- **Semver-stable Rust library crate**: rejected because freezing internal module layouts (such as `src/commands/*` pass-throughs or `RouteEntry.baseline`) prevents deepening shallow modules without serving any external Rust crate consumers.
