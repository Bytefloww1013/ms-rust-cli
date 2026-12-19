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
