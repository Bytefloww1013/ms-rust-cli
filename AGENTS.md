# ms-rust-cli: notes for agents

Rust CLI project. Stack: rust (cargo).

## Key files

- [README.md](README.md): project overview and setup.
- [project_structure.json](project_structure.json): allowed top-level layout and paths.
- [scripts/verify.sh](scripts/verify.sh): single verification entrypoint.

## Rules

- Keep `CLAUDE.md` as `@AGENTS.md` and keep this file under 60 lines.
- Stop and confirm before any destructive or irreversible step.
- Run `bash scripts/verify.sh` before finishing any change.

## CodeGraph

When `.codegraph/` exists at the repo root, use the `codegraph_explore` MCP tool (or `codegraph explore "<query>"` via shell) before `rg`/grep or reading files to locate symbols, trace call paths, check callers/blast radius, or read symbol/file source. Read non-indexed files (Markdown, TOML, JSON) directly.

## Agent skills

### Issue tracker

GitHub Issues in `Bytefloww1013/ms-rust-cli` via `gh` (`PRs as a request surface: no`). See `docs/agents/issue-tracker.md`.

### Triage labels

Default five canonical labels (`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context (`GLOSSARY.md` + `docs/adr/` at the repo root, created lazily). See `docs/agents/domain.md`.
