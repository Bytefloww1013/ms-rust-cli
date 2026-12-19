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
Microsoft's combined Rust guidelines file. Refresh it and its hash in
[guidelines/all.txt.sha256](guidelines/all.txt.sha256):

```bash
bash scripts/update_guidelines.sh
```

Check for upstream drift without changing files:

```bash
bash scripts/update_guidelines.sh --check
```

The check exits 0 on a match, 1 on drift and 2 when the download fails.

The [guidelines-drift workflow](.github/workflows/guidelines-drift.yml) runs the
check weekly and on manual dispatch. It fails when the copy has drifted.
