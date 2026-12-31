//! In-process command runner for `msrust`.
//!
//! The runner parses arguments, dispatches commands, and returns stdout,
//! stderr diagnostic lines, and the process exit code as plain data so tests
//! and the binary share one execution path.

use std::ffi::{OsStr, OsString};

use clap::{CommandFactory, Parser};

use crate::agents;
use crate::cli::{AgentsArgs, Cli, Command, InfoArgs, ListArgs, RouteArgs, SearchArgs, ShowArgs};
use crate::corpus::{Corpus, GUIDELINES_TEXT, Guideline, corpus};
use crate::error::CliError;
use crate::output::{InfoEntry, ListEntry, Output, SearchEntry, ShowEntry, TopicEntry};
use crate::route::{MAX_RS_FILES, RouteRequest, route};
use crate::search::{SearchOptions, search};

/// License text for the embedded guidelines.
const LICENSE: &str = include_str!("../guidelines/LICENSE");

/// SHA-256 digest of the embedded guidelines text.
const GUIDELINES_SHA256: &str = include_str!("../guidelines/all.txt.sha256");

/// Prefix of the upstream generation date line.
const GENERATED_PREFIX: &str = "It was last generated on: ";

/// Result of running one `msrust` command line in-process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutcome {
    /// Text written to stdout, including its trailing newline when non-empty.
    pub stdout: String,
    /// Diagnostic lines written to stderr, without line endings.
    pub stderr: Vec<String>,
    /// Process exit code: 0 success, 1 command error, 2 usage error.
    pub exit_code: u8,
}

/// Run one `msrust` invocation with arguments excluding the program name.
#[must_use]
pub fn run<I, S>(args: I) -> CliOutcome
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let invocation = std::iter::once(OsString::from("msrust"))
        .chain(args.into_iter().map(|arg| arg.as_ref().to_owned()));
    let Cli { json, command } = match Cli::try_parse_from(invocation) {
        Ok(cli) => cli,
        Err(error) => return clap_outcome(&error),
    };
    if json && matches!(&command, Command::Info(args) if args.license) {
        return info_license_conflict();
    }

    let mut diagnostics = Vec::new();
    let result = execute(&command, &mut diagnostics).and_then(|output| output.render(json));
    match result {
        Ok(rendered) if !json && rendered.is_empty() => {
            diagnostics.push(empty_output_note(&command));
            CliOutcome {
                stdout: String::new(),
                stderr: diagnostics,
                exit_code: 0,
            }
        }
        Ok(rendered) => CliOutcome {
            stdout: format!("{rendered}\n"),
            stderr: diagnostics,
            exit_code: 0,
        },
        Err(error) => {
            diagnostics.extend(diagnostic_lines(&error.to_string()));
            CliOutcome {
                stdout: String::new(),
                stderr: diagnostics,
                exit_code: error.exit_code(),
            }
        }
    }
}

fn clap_outcome(error: &clap::Error) -> CliOutcome {
    let rendered = error.render().to_string();
    let exit_code = u8::try_from(error.exit_code()).unwrap_or(2);
    if error.use_stderr() {
        CliOutcome {
            stdout: String::new(),
            stderr: diagnostic_lines(&rendered),
            exit_code,
        }
    } else {
        CliOutcome {
            stdout: rendered,
            stderr: Vec::new(),
            exit_code,
        }
    }
}

fn info_license_conflict() -> CliOutcome {
    let mut root = Cli::command();
    root.build();
    let info = root
        .find_subcommand_mut("info")
        .expect("info subcommand is defined in Cli");
    clap_outcome(&info.error(
        clap::error::ErrorKind::ArgumentConflict,
        "the argument '--license' cannot be used with '--json'",
    ))
}

fn diagnostic_lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn empty_output_note(command: &Command) -> String {
    match command {
        Command::Topics(_) => "no sections found".to_owned(),
        Command::List(args) => args.topic.as_deref().map_or_else(
            || "no guidelines found".to_owned(),
            |topic| format!("no guidelines in topic {topic}"),
        ),
        Command::Show(args) => match args.targets.as_slice() {
            [target] => format!("no guidelines in topic {target}"),
            [] => "no guidelines found".to_owned(),
            targets => format!("no guidelines in topics {}", targets.join(", ")),
        },
        // `search_output` returns a no-hits error instead of an empty `Output::Search`.
        Command::Search(_) => "no guidelines match".to_owned(),
        Command::Agents(_) => "no agent instructions found".to_owned(),
        Command::Info(_) => "no tool information found".to_owned(),
        Command::Route(_) => "no guidelines found".to_owned(),
    }
}

fn execute(command: &Command, diagnostics: &mut Vec<String>) -> Result<Output, CliError> {
    match command {
        Command::Topics(_) => Ok(topics_output(corpus())),
        Command::List(args) => list_output(args, corpus()),
        Command::Show(args) => show_output(args, corpus()),
        Command::Search(args) => search_output(args, corpus()),
        Command::Agents(args) => agents_output(args),
        Command::Info(args) => Ok(info_output(args)),
        Command::Route(args) => route_output(args, corpus(), diagnostics),
    }
}

fn topics_output(corpus: &Corpus) -> Output {
    let entries = corpus
        .sections()
        .iter()
        .map(|section| TopicEntry {
            slug: section.slug().to_owned(),
            title: section.title.clone(),
            count: section.guidelines.len(),
        })
        .collect();
    Output::Topics(entries)
}

fn list_output(args: &ListArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let entries = if let Some(topic) = &args.topic {
        let section = corpus
            .section_by_slug(topic)
            .ok_or_else(|| topic_not_found(corpus, topic))?;
        let slug = section.slug();
        section
            .guidelines
            .iter()
            .map(|guideline| list_entry(slug, guideline))
            .collect()
    } else {
        let mut entries = Vec::new();
        for section in corpus.sections() {
            let slug = section.slug();
            for guideline in &section.guidelines {
                entries.push(list_entry(slug, guideline));
            }
        }
        entries
    };
    Ok(Output::List(entries))
}

fn list_entry(slug: &str, guideline: &Guideline) -> ListEntry {
    ListEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: slug.to_owned(),
        why: guideline.why.clone(),
    }
}

fn show_output(args: &ShowArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let mut entries = Vec::new();
    for target in &args.targets {
        if let Some(guideline) = corpus.guideline(target) {
            let section = corpus.section_slug(&guideline.section);
            entries.push(show_entry(guideline, section));
        } else if let Some(section) = corpus.section_by_slug(target) {
            let slug = section.slug();
            for guideline in &section.guidelines {
                entries.push(show_entry(guideline, slug));
            }
        } else {
            return Err(not_found(corpus, target));
        }
    }
    Ok(Output::Show(entries))
}

fn show_entry(guideline: &Guideline, section: &str) -> ShowEntry {
    ShowEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: section.to_owned(),
        why: guideline.why.clone(),
        version: guideline.version.clone(),
        body: guideline.body.clone(),
    }
}

fn search_output(args: &SearchArgs, corpus: &Corpus) -> Result<Output, CliError> {
    let topic = match &args.topic {
        Some(topic) => {
            let section = corpus
                .section_by_slug(topic)
                .ok_or_else(|| topic_not_found(corpus, topic))?;
            Some(section.slug().to_owned())
        }
        None => None,
    };
    let query = args.words.join(" ");
    let options = SearchOptions {
        limit: args.limit,
        topic,
    };
    let hits = search(corpus, &query, &options);
    if hits.is_empty() {
        return Err(CliError::no_hits(query));
    }
    let entries = hits
        .into_iter()
        .map(|hit| search_entry(corpus, hit.guideline, hit.score, args.full))
        .collect();
    Ok(Output::Search(entries))
}

fn search_entry(corpus: &Corpus, guideline: &Guideline, score: f64, full: bool) -> SearchEntry {
    SearchEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: corpus.section_slug(&guideline.section).to_owned(),
        why: guideline.why.clone(),
        score,
        body: full.then(|| guideline.body.clone()),
        version: guideline.version.clone(),
    }
}

fn agents_output(args: &AgentsArgs) -> Result<Output, CliError> {
    if let Some(path) = &args.write {
        agents::write_block(path)?;
        return Ok(Output::Written(path.display().to_string()));
    }
    Ok(Output::Agents(agents::BLOCK.to_owned()))
}

fn info_output(args: &InfoArgs) -> Output {
    if args.license {
        return Output::License(LICENSE.trim_end().to_owned());
    }
    Output::Info(InfoEntry {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        guidelines_sha256: GUIDELINES_SHA256.trim().to_owned(),
        guidelines_date: guidelines_date().to_owned(),
    })
}

fn guidelines_date() -> &'static str {
    GUIDELINES_TEXT
        .lines()
        .find_map(|line| line.strip_prefix(GENERATED_PREFIX))
        .map_or("unknown", str::trim)
}

fn route_output(
    args: &RouteArgs,
    corpus: &Corpus,
    diagnostics: &mut Vec<String>,
) -> Result<Output, CliError> {
    let mut request = RouteRequest::new(args.task.clone(), args.files.clone(), args.repo.clone());
    request.expand = args.expand;
    let result = route(corpus, &request)?;
    for warning in &result.warnings {
        diagnostics.push(format!("msrust route: {warning}"));
    }
    if result.truncated_rs_files {
        diagnostics.push(format!(
            "msrust route: stopped scanning .rs files after {MAX_RS_FILES} files"
        ));
    }
    let task_only = args.task.is_some() && args.files.is_empty() && args.repo.is_none();
    let has_selected = !result.selected.is_empty() || !result.topics.is_empty();
    if task_only && !has_selected {
        diagnostics.push("msrust route: no guidelines match the task".to_owned());
    }
    Ok(Output::Route(result))
}

fn not_found(corpus: &Corpus, query: &str) -> CliError {
    CliError::not_found(query, corpus.suggestions(query))
}

fn topic_not_found(corpus: &Corpus, query: &str) -> CliError {
    CliError::topic_not_found(query, corpus.topic_suggestions(query))
}
