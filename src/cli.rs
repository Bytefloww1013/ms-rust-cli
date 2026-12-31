//! Command-line definitions for `msrust`.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use clap::{ArgGroup, Args, ColorChoice, CommandFactory, Parser, Subcommand};

/// Query Microsoft's Pragmatic Rust Guidelines from the command line.
#[derive(Debug, Parser)]
#[command(
    name = "msrust",
    version,
    about = "Print Microsoft Pragmatic Rust Guidelines as Markdown or JSON.",
    after_help = "Example:\n  msrust show M-APP-ERROR\n\nUnofficial tool: Microsoft did not write it and does not endorse it.",
    arg_required_else_help = true,
    subcommand_required = true,
    color = ColorChoice::Never
)]
pub struct Cli {
    /// Print one JSON document instead of Markdown text.
    #[arg(long, global = true)]
    pub json: bool,
    /// Subcommand to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Subcommands exposed by `msrust`.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List every section with its slug, title, and guideline count.
    #[command(after_help = "Example:\n  msrust topics --json")]
    Topics(TopicsArgs),
    /// List guidelines with their id, title, and why text.
    #[command(after_help = "Example:\n  msrust list --topic universal")]
    List(ListArgs),
    /// Print the full Markdown of guidelines or sections.
    #[command(after_help = "Example:\n  msrust show M-APP-ERROR")]
    Show(ShowArgs),
    /// Rank guidelines by relevance to a query.
    #[command(after_help = "Example:\n  msrust search unsafe --limit 3")]
    Search(SearchArgs),
    /// Print instructions for agents, or write them to a Markdown file.
    #[command(after_help = "Example:\n  msrust agents --write AGENTS.md")]
    Agents(AgentsArgs),
    /// Print the tool version and embedded guidelines metadata.
    #[command(after_help = "Example:\n  msrust info --json")]
    Info(InfoArgs),
    /// Select guidelines for a task, source file, or repository.
    #[command(after_help = "Example:\n  msrust route --file src/lib.rs")]
    Route(RouteArgs),
}

/// Arguments for the `topics` command.
#[derive(Debug, Args)]
pub struct TopicsArgs;

/// Arguments for the `list` command.
#[derive(Debug, Args)]
pub struct ListArgs {
    /// Limit the list to one section slug, such as universal.
    #[arg(long, value_name = "SLUG")]
    pub topic: Option<String>,
}

/// Arguments for the `show` command.
#[derive(Debug, Args)]
pub struct ShowArgs {
    /// Guideline id or topic slug to print. Repeat the argument for more items.
    #[arg(value_name = "ID|TOPIC", required = true)]
    pub targets: Vec<String>,
}

/// Arguments for the `search` command.
#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Words to rank guidelines by.
    #[arg(value_name = "WORDS", required = true)]
    pub words: Vec<String>,
    /// Maximum number of hits to print.
    #[arg(
        long,
        value_name = "N",
        default_value_t = crate::search::DEFAULT_LIMIT,
        value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..)
    )]
    pub limit: usize,
    /// Limit the search to one section slug, such as universal.
    #[arg(long, value_name = "SLUG")]
    pub topic: Option<String>,
    /// Print each hit's full Markdown body after its summary line.
    #[arg(long)]
    pub full: bool,
}

/// Arguments for the `agents` command.
#[derive(Debug, Args)]
pub struct AgentsArgs {
    /// Write the block into this file, replacing an existing block or appending one.
    #[arg(long, value_name = "FILE")]
    pub write: Option<PathBuf>,
}

/// Arguments for the `info` command.
#[derive(Debug, Args)]
pub struct InfoArgs {
    /// Print the license text for the embedded guidelines.
    #[arg(long, conflicts_with = "json")]
    pub license: bool,
}

/// Arguments for the `route` command.
#[derive(Debug, Args)]
#[command(group(
    ArgGroup::new("input")
        .required(true)
        .multiple(true)
        .arg("task")
        .arg("files")
        .arg("repo")
))]
pub struct RouteArgs {
    /// Task text to match through ranked search.
    #[arg(long, value_name = "TEXT")]
    pub task: Option<String>,
    /// Rust source or Cargo.toml file to scan. Repeat the argument for more files.
    #[arg(long = "file", value_name = "PATH")]
    pub files: Vec<PathBuf>,
    /// Repository directory whose Cargo.toml and .rs files are scanned.
    #[arg(long, value_name = "DIR")]
    pub repo: Option<PathBuf>,
    /// Expand matched sections into individual guideline entries.
    #[arg(long)]
    pub expand: bool,
}

/// Parse `msrust` arguments excluding the program name.
///
/// # Errors
///
/// Returns a clap error for usage errors, including `--json` combined with
/// `info --license`.
pub fn parse<I, S>(args: I) -> Result<Cli, clap::Error>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let invocation = std::iter::once(OsString::from("msrust"))
        .chain(args.into_iter().map(|arg| arg.as_ref().to_owned()));
    let cli = Cli::try_parse_from(invocation)?;
    if cli.json && matches!(&cli.command, Command::Info(args) if args.license) {
        return Err(info_license_conflict());
    }
    Ok(cli)
}

fn info_license_conflict() -> clap::Error {
    let mut root = Cli::command();
    root.build();
    root.find_subcommand_mut("info")
        .expect("info subcommand is defined in Cli")
        .error(
            clap::error::ErrorKind::ArgumentConflict,
            "the argument '--license' cannot be used with '--json'",
        )
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::parse;

    #[test]
    fn parse_rejects_license_with_json_in_both_orders() {
        let after_info = parse(["info", "--license", "--json"]).expect_err("conflict is rejected");
        assert_eq!(after_info.kind(), ErrorKind::ArgumentConflict);
        assert_eq!(after_info.exit_code(), 2);
        assert!(after_info.use_stderr());
        assert_eq!(
            after_info.render().to_string(),
            "error: the argument '--license' cannot be used with '--json'\n\n\
             Usage: msrust info --license\n\n\
             For more information, try '--help'.\n"
        );

        let before_info = parse(["--json", "info", "--license"]).expect_err("conflict is rejected");
        assert_eq!(before_info.kind(), ErrorKind::ArgumentConflict);
        assert_eq!(before_info.exit_code(), 2);
        assert!(before_info.use_stderr());
        assert_eq!(
            before_info.render().to_string(),
            "error: the argument '--license' cannot be used with '--json'\n\n\
             Usage: msrust info [OPTIONS]\n\n\
             For more information, try '--help'.\n"
        );
    }

    #[test]
    fn parse_accepts_license_without_json() {
        let cli = parse(["info", "--license"]).expect("license parses without json");
        assert!(!cli.json);
    }
}
