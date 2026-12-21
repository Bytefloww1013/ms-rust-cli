# ms-rust-cli

`msrust` reads Microsoft's Pragmatic Rust Guidelines from the command line.
The guidelines are embedded in the binary, so commands work offline and return
plain Markdown or JSON.

This is an independent tool. Microsoft did not write it and does not endorse it.

## Install

Install `msrust` with Rust 1.89 or later. The final argument names the package,
because the test fixtures in the repository are packages too:

```bash
cargo install --locked --git https://github.com/Bytefloww1013/ms-rust-cli ms-rust-cli
```

Add `--force` to replace an existing install. Make sure Cargo's `bin` directory
is on your `PATH`, then verify the embedded guidelines:

```bash
msrust info
```

## Usage

Run `msrust route` before you write or review Rust code, then read the
selected guidelines with `msrust show`:

1. Route a task, a source file, or a repository: `msrust route --task "add error handling" --repo .`
2. Read each selected guideline in full: `msrust show M-APP-ERROR`
3. Browse a selected topic: `msrust list --topic universal`, or print all of its guidelines with `msrust show universal`
4. Search for anything else: `msrust search error --limit 5`

Add the global `--json` flag to any command (except `msrust info --license`) to
print one JSON document instead of Markdown text.

### `msrust topics`

List every section with its slug, title, and guideline count.

```bash
msrust topics
```

### `msrust list`

List guideline ids, titles, and why text. Pass `--topic <SLUG>` to limit the
list to one section slug.

```bash
msrust list --topic universal
```

### `msrust show`

Print one or more guidelines by id, or every guideline in a topic slug. Repeat
the positional argument to print several items in one call.

```bash
msrust show M-APP-ERROR
msrust show M-APP-ERROR M-PANIC-ON-BUG
msrust show universal
```

### `msrust route`

Select the guidelines and topics that apply to a task, source file, or
repository. You must pass at least one of `--task`, `--file`, or `--repo`, and
you can combine them. Repeat `--file` to scan multiple files.

`msrust route` scans `Cargo.toml` and `.rs` files. A repository scan stops
reading `.rs` files after 2,000 files and prints a note on stderr. Output groups
three lists: selected guidelines (task hits and guideline-specific rules),
selected topics (whole sections matched by a rule, with guideline counts), and
universal baseline guidelines.

Run `msrust show <ID>` to read a guideline in full, and
`msrust list --topic <slug>` (or `msrust show <slug>`) to browse a topic. Pass
`--expand` to turn matched sections into individual guideline entries instead
of listing them as topics.

```bash
msrust route --task "<what you are about to do>" --repo .
msrust route --file src/lib.rs --file Cargo.toml
msrust route --repo . --expand
```

### `msrust search`

Rank guidelines by relevance to a query. Pass `--limit <N>` to cap the number
of hits (default `10`, minimum `1`). Pass `--topic <SLUG>` to search one
section, and pass `--full` to include each matching guideline's full Markdown
body.

```bash
msrust search <words>
msrust search <words> --limit 5 --topic universal
msrust search <words> --full
```

### `msrust agents`

Print the instruction block for an `AGENTS.md` or `CLAUDE.md` file. Pass
`--write <FILE>` to place the block between `<!-- msrust:start -->` and
`<!-- msrust:end -->` markers in a file.

- If the file does not exist, `msrust agents --write` creates it.
- If the file has no markers, the command appends the block.
- If the file has one valid marker pair, the command replaces the text between
  the markers and keeps all text outside them.
- If the markers are duplicated, missing a partner, or out of order, the
  command leaves the file unchanged and exits with code `1`.

On success, `--write` prints `Wrote agent instructions to <FILE>`.

```bash
msrust agents
msrust agents --write AGENTS.md
```

### `msrust info`

Print the tool version, the SHA-256 digest of the embedded guidelines, and the
upstream generation date. Pass `--license` to print Microsoft's MIT license for
the guidelines. `--license` cannot be combined with `--json`.

```bash
msrust info
msrust info --json
msrust info --license
```

## JSON contract

Every command except `msrust info --license` accepts `--json` and prints one
pretty-printed JSON document to stdout. `msrust agents` prints the Markdown
block as a JSON string, and `msrust agents --write <file>` prints
`{"written": string}`.

The data commands use these shapes:

- `topics`: an array of `{"slug": string, "title": string, "count": integer}`.
- `list`: an array of `{"id": string, "title": string, "section": string, "why": string}`.
- `show`: an array of `{"id": string, "title": string, "section": string, "why": string, "version": string | null, "body": string}`.
- `search`: an array of `{"id": string, "title": string, "section": string, "why": string, "score": number, "body"?: string}`. The `body` field appears only when you pass `--full`.
- `info`: an object `{"version": string, "guidelines_sha256": string, "guidelines_date": string}`.
- `route`: an object `{"selected": [{"id": string, "title": string, "why": string, "section": string, "reasons": [string]}], "topics": [{"slug": string, "title": string, "count": integer, "reasons": [string]}], "baseline": [{"id": string, "title": string, "why": string, "section": string}]}`.

## Exit codes

- `0`: the command succeeded. If a text command other than `search` returns no
  entries, it prints a note on stderr. With `--json`, an empty list prints
  `[]`. A task-only `route` with no task matches prints a note on stderr,
  prints the baseline guidelines, and still exits `0`.
- `1`: a not-found lookup, a `search` query with no hits, a file read or write
  error, a marker error in `agents --write`, or a JSON rendering error.
- `2`: a usage error, such as an unknown flag, a missing argument, `--json`
  with `info --license`, or no subcommand.

## Compared with a skill file

A skill file gives an agent the guidelines as one document. This CLI looks up
one guideline at a time with `msrust show`, searches the corpus with
`msrust search`, routes from code signals with `msrust route`, and works in any
agent that can run a shell command.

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

The check exits `0` on a match, `1` on drift, and `2` when the download fails,
the download is empty, the hash tool fails, or the script gets a usage error.

The [guidelines-drift workflow](.github/workflows/guidelines-drift.yml) runs the
check weekly and on manual dispatch. It fails when the copy has drifted.

## Development

Install the binary from a checkout:

```bash
cargo install --path .
```

The checkout uses the stable toolchain that [rust-toolchain.toml](rust-toolchain.toml) names.

Run all repository checks:

```bash
bash scripts/verify.sh
```

## License

The CLI source is MIT licensed. See [LICENSE](LICENSE).

The Pragmatic Rust Guidelines in [guidelines/all.txt](guidelines/all.txt) are
copyright Microsoft Corporation and MIT licensed. The license text is in
[guidelines/LICENSE](guidelines/LICENSE), and `msrust info --license` prints it.
