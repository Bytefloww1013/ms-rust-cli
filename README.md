# ms-rust-cli

Rust CLI project.

## Setup

Requires a Rust toolchain (see [rust-toolchain.toml](rust-toolchain.toml)).

```bash
cargo build --locked
cargo run --locked
```

## Verification

Run all repository checks:

```bash
bash scripts/verify.sh
```

## Refreshing the guidelines

The vendored copy in [guidelines/all.txt](guidelines/all.txt) comes from
Microsoft's combined Rust guidelines file. Refresh it and its hash:

```bash
bash scripts/update_guidelines.sh
```

Check for upstream drift without changing files:

```bash
bash scripts/update_guidelines.sh --check
```

A weekly workflow runs the check and fails when the copy has drifted.
