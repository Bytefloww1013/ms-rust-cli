# ms-rust-cli

`msrust` reads Microsoft's Pragmatic Rust Guidelines from the command line.
The guidelines are embedded in the binary, so commands work offline and return
plain Markdown or JSON.

This is an independent tool. Microsoft did not write it and does not endorse it.

## Install

Install the binary with Rust 1.89 or later. The last argument names the
package, because the test fixtures in the repository are packages too:

```bash
cargo install --locked --git https://github.com/Bytefloww1013/ms-rust-cli ms-rust-cli
```

Then check the embedded guidelines with `msrust info`.

## Commands

Add `--json` to any command to print one JSON document instead of Markdown
text.

### `msrust topics`

List every section with its slug, title, and guideline count.

```bash
msrust topics
```

### `msrust list`

List guideline ids, titles, and why text. Pass `--topic` to limit the list to
one section slug.

```bash
msrust list --topic universal
```

### `msrust show`

Print one guideline by id, or every guideline in a topic slug.

```bash
msrust show M-APP-ERROR
```

### `msrust route`

Select the guidelines and topics that apply to a task, source file, or
repository. Output groups three lists: selected guidelines (task hits and
guideline-specific rules), selected topics (whole sections matched by a rule,
with guideline counts), and universal baseline guidelines.

Run `msrust show <ID>` to read a guideline in full, and
`msrust list --topic <slug>` (or `msrust show <slug>`) to browse a topic. Pass
`--expand` to expand matched sections into individual guideline entries instead
of listing them as topics.

```bash
msrust route --task "<what you are about to do>" --repo .
msrust route --file src/lib.rs
msrust route --repo . --expand
```

### `msrust search`

Find guidelines that answer a question. Pass `--full` to print the matching
guideline text.

```bash
msrust search <words>
msrust search <words> --full
```

### `msrust agents`

Print the instruction block for an `AGENTS.md` or `CLAUDE.md` file. Pass
`--write` to place the block between `<!-- msrust:start -->` and
`<!-- msrust:end -->` markers in a file. A file without markers gets the block
appended. A file with an old block keeps its text outside the markers. A
missing file is created. `--write` prints a confirmation naming the file.

```bash
msrust agents
msrust agents --write AGENTS.md
```

### `msrust info`

Print the tool version, the SHA-256 digest of the embedded guidelines, and the
upstream generation date. Pass `--license` to print Microsoft's MIT license for
the guidelines.

```bash
msrust info
msrust info --json
msrust info --license
```

## JSON contract

Every command accepts `--json` and prints one JSON document to stdout. `agents`
prints the Markdown block as a JSON string, and `agents --write <file>` prints
an object `{"written": string}`. `info --license` conflicts with `--json`.

The data commands use these object fields:

- `topics`: an array of `{"slug": string, "title": string, "count": integer}`.
- `list`: an array of `{"id": string, "title": string, "section": string, "why": string}`.
- `show`: an array of `{"id": string, "title": string, "section": string, "why": string, "version": string | null, "body": string}`.
- `info`: an object `{"version": string, "guidelines_sha256": string, "guidelines_date": string}`.
- `route`: an object `{"selected": [{"id": string, "title": string, "why": string, "section": string, "reasons": [string]}], "topics": [{"slug": string, "title": string, "count": integer, "reasons": [string]}], "baseline": [{"id": string, "title": string, "why": string, "section": string}]}`.

`search` also accepts `--json` and prints one JSON document.

## Exit codes

- `0`: the command succeeded. An empty text result prints a note on stderr, and an empty JSON result prints `[]`.
- `1`: a not-found lookup, a file read or write error, or a JSON rendering error.
- `2`: a usage error, such as an unknown flag, a missing argument, or no subcommand.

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

The check exits 0 on a match, 1 on drift and 2 when the download fails, the
download is empty, the hash tool fails or the script gets a usage error.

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
