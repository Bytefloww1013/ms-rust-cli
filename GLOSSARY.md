# ms-rust-cli

Command-line tool that indexes Microsoft's Pragmatic Rust Guidelines and selects relevant **Guidelines** for a task, source file, or repository.

## Language

**Corpus**:
The complete embedded collection of Microsoft's Pragmatic Rust **Guidelines**, organized into ordered **Sections**.
_Avoid_: Database, catalog, handbook

**Section**:
A named topic grouping of related **Guidelines** inside the **Corpus**, identified by a normalized slug.
_Avoid_: Category, chapter, group

**Guideline**:
A single prescriptive Rust rule in the **Corpus**, identified by its `M-*` id, title, rationale, and full text.
_Avoid_: Entry, item, recommendation

**Manifest**:
A `Cargo.toml` file describing a Rust package or workspace, used to derive package **Signals** and **Workspace Scope**.
_Avoid_: Config file, project file

**Workspace Scope**:
The set of nested packages a root **Manifest** includes via workspace members, exclusions, and path dependencies.
_Avoid_: Repo filter, crate list

**Signal**:
A static fact detected in Rust source text, a **Manifest**, or directory layout that maps to **Guidelines** or **Sections**.
_Avoid_: Trigger, marker, heuristic

**Repository Scan**:
The single pass over explicit files and an optional repository directory that collects **Signals**, warnings, and file-cap status while respecting **Workspace Scope**.
_Avoid_: Walker, file collector

**Task Match**:
A **Guideline** selected from free-form task text using corpus relevance scoring, exact id lookup, stop-word filtering, and phrase expansion.
_Avoid_: Task search, query hit

**Match Provenance**:
The explanation of why a **Task Match** was selected, recording whether it matched by exact id and which query words matched.
_Avoid_: Debug info, match trace

**Selected Guideline**:
A **Guideline** explicitly matched by a **Task Match** or a **Signal** rule, carrying one or more selection reasons.
_Avoid_: Primary entry, matched item

**Selected Topic**:
A **Section** matched as a whole by a **Signal** rule when expansion is off, summarized by slug, title, count, and reasons.
_Avoid_: Matched section, topic hit

**Baseline Guideline**:
A universal **Guideline** always included at the end of a route result without per-input selection reasons.
_Avoid_: Default guideline, fallback entry

**CLI Contract**:
The stable user-facing behavior of the `msrust` binary: flags, stdout text, JSON shapes, stderr warnings and notes, and exit codes.
_Avoid_: Public API, binary spec

