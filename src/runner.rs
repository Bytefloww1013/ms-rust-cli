//! In-process command runner for `msrust`.
//!
//! The runner parses arguments, dispatches commands, and returns stdout,
//! stderr diagnostic lines, and the process exit code as plain data so tests
//! and the binary share one execution path.

use std::ffi::OsStr;

use crate::agents;
use crate::cli::{
    self, AgentsArgs, Cli, Command, InfoArgs, ListArgs, RouteArgs, SearchArgs, ShowArgs,
};
use crate::corpus::{Corpus, GUIDELINES_TEXT, Guideline, corpus};
use crate::error::CliError;
use crate::output::{InfoEntry, ListEntry, Output, SearchEntry, ShowEntry, TopicEntry};
use crate::route::{RouteRequest, route};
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

/// Output of one command builder plus its note when its rendered text is empty.
#[derive(Debug)]
struct CommandOutput {
    output: Output,
    empty_note: Option<String>,
}

/// Run one `msrust` invocation with arguments excluding the program name.
#[must_use]
pub fn run<I, S>(args: I) -> CliOutcome
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let Cli { json, command } = match cli::parse(args) {
        Ok(cli) => cli,
        Err(error) => return clap_outcome(&error),
    };

    let mut diagnostics = Vec::new();
    let result =
        execute(&command, &mut diagnostics).and_then(|CommandOutput { output, empty_note }| {
            output.render(json).map(|rendered| (rendered, empty_note))
        });
    match result {
        Ok((rendered, empty_note)) if !json && rendered.is_empty() => {
            if let Some(note) = empty_note {
                diagnostics.push(note);
            }
            CliOutcome {
                stdout: String::new(),
                stderr: diagnostics,
                exit_code: 0,
            }
        }
        Ok((rendered, _)) => CliOutcome {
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

fn diagnostic_lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

fn execute(command: &Command, diagnostics: &mut Vec<String>) -> Result<CommandOutput, CliError> {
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

fn topics_output(corpus: &Corpus) -> CommandOutput {
    let entries = corpus
        .sections()
        .iter()
        .map(|section| TopicEntry {
            slug: section.slug().to_owned(),
            title: section.title.clone(),
            count: section.guidelines.len(),
        })
        .collect();
    CommandOutput {
        output: Output::Topics(entries),
        empty_note: Some("no sections found".to_owned()),
    }
}

fn list_output(args: &ListArgs, corpus: &Corpus) -> Result<CommandOutput, CliError> {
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
    let note = args.topic.as_deref().map_or_else(
        || "no guidelines found".to_owned(),
        |topic| format!("no guidelines in topic {topic}"),
    );
    Ok(CommandOutput {
        output: Output::List(entries),
        empty_note: Some(note),
    })
}

fn list_entry(slug: &str, guideline: &Guideline) -> ListEntry {
    ListEntry {
        id: guideline.id.as_str().to_owned(),
        title: guideline.title.clone(),
        section: slug.to_owned(),
        why: guideline.why.clone(),
    }
}

fn show_output(args: &ShowArgs, corpus: &Corpus) -> Result<CommandOutput, CliError> {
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
    let note = match args.targets.as_slice() {
        [target] => format!("no guidelines in topic {target}"),
        [] => "no guidelines found".to_owned(),
        targets => format!("no guidelines in topics {}", targets.join(", ")),
    };
    Ok(CommandOutput {
        output: Output::Show(entries),
        empty_note: Some(note),
    })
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

fn search_output(args: &SearchArgs, corpus: &Corpus) -> Result<CommandOutput, CliError> {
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
    // `search_output` returns a no-hits error instead of an empty `Output::Search`.
    Ok(CommandOutput {
        output: Output::Search(entries),
        empty_note: Some("no guidelines match".to_owned()),
    })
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

fn agents_output(args: &AgentsArgs) -> Result<CommandOutput, CliError> {
    let output = if let Some(path) = &args.write {
        agents::write_block(path)?;
        Output::Written(path.display().to_string())
    } else {
        Output::Agents(agents::BLOCK.to_owned())
    };
    Ok(CommandOutput {
        output,
        empty_note: Some("no agent instructions found".to_owned()),
    })
}

fn info_output(args: &InfoArgs) -> CommandOutput {
    let output = if args.license {
        Output::License(LICENSE.trim_end().to_owned())
    } else {
        Output::Info(InfoEntry {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            guidelines_sha256: GUIDELINES_SHA256.trim().to_owned(),
            guidelines_date: guidelines_date().to_owned(),
        })
    };
    CommandOutput {
        output,
        empty_note: Some("no tool information found".to_owned()),
    }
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
) -> Result<CommandOutput, CliError> {
    let mut request = RouteRequest::new(args.task.clone(), args.files.clone(), args.repo.clone());
    request.expand = args.expand;
    let result = route(corpus, &request)?;
    for diagnostic in result.diagnostics() {
        diagnostics.push(format!("msrust route: {diagnostic}"));
    }
    Ok(CommandOutput {
        output: Output::Route(result),
        empty_note: Some("no guidelines found".to_owned()),
    })
}

fn not_found(corpus: &Corpus, query: &str) -> CliError {
    CliError::not_found(query, corpus.suggestions(query))
}

fn topic_not_found(corpus: &Corpus, query: &str) -> CliError {
    CliError::topic_not_found(query, corpus.topic_suggestions(query))
}

#[cfg(test)]
mod tests {
    use super::{
        AgentsArgs, Corpus, InfoArgs, ListArgs, Output, RouteArgs, SearchArgs, ShowArgs,
        agents_output, corpus, info_output, list_output, route_output, search_output, show_output,
        topics_output,
    };

    #[test]
    fn every_command_builder_attaches_its_empty_note() {
        let empty = Corpus::parse("");
        let topics = topics_output(&empty);
        assert_eq!(topics.output, Output::Topics(Vec::new()));
        assert_eq!(topics.empty_note.as_deref(), Some("no sections found"));

        let list_all = list_output(&ListArgs { topic: None }, &empty).expect("list succeeds");
        assert_eq!(list_all.output, Output::List(Vec::new()));
        assert_eq!(list_all.empty_note.as_deref(), Some("no guidelines found"));

        let list_topic = list_output(
            &ListArgs {
                topic: Some("safety".to_owned()),
            },
            corpus(),
        )
        .expect("empty topic list succeeds");
        assert_eq!(list_topic.output, Output::List(Vec::new()));
        assert_eq!(
            list_topic.empty_note.as_deref(),
            Some("no guidelines in topic safety")
        );

        let single_target = show_output(
            &ShowArgs {
                targets: vec!["safety".to_owned()],
            },
            corpus(),
        )
        .expect("empty topic show succeeds");
        assert_eq!(single_target.output, Output::Show(Vec::new()));
        assert_eq!(
            single_target.empty_note.as_deref(),
            Some("no guidelines in topic safety")
        );

        let no_targets = show_output(&ShowArgs { targets: vec![] }, corpus())
            .expect("empty target list succeeds");
        assert_eq!(no_targets.output, Output::Show(Vec::new()));
        assert_eq!(
            no_targets.empty_note.as_deref(),
            Some("no guidelines found")
        );

        let multiple_targets = show_output(
            &ShowArgs {
                targets: vec!["safety".to_owned(), "library-guidelines".to_owned()],
            },
            corpus(),
        )
        .expect("empty multi-topic show succeeds");
        assert_eq!(multiple_targets.output, Output::Show(Vec::new()));
        assert_eq!(
            multiple_targets.empty_note.as_deref(),
            Some("no guidelines in topics safety, library-guidelines")
        );

        let search = search_output(
            &SearchArgs {
                words: vec!["unsafe".to_owned()],
                limit: 1,
                topic: None,
                full: false,
            },
            corpus(),
        )
        .expect("search hits exist");
        assert!(matches!(search.output, Output::Search(_)));
        assert_eq!(search.empty_note.as_deref(), Some("no guidelines match"));

        let agents = agents_output(&AgentsArgs { write: None }).expect("agents succeeds");
        assert_eq!(
            agents.empty_note.as_deref(),
            Some("no agent instructions found")
        );

        let info = info_output(&InfoArgs { license: false });
        assert_eq!(
            info.empty_note.as_deref(),
            Some("no tool information found")
        );
        let license = info_output(&InfoArgs { license: true });
        assert_eq!(
            license.empty_note.as_deref(),
            Some("no tool information found")
        );

        let mut diagnostics = Vec::new();
        let route = route_output(
            &RouteArgs {
                task: Some("unsafe".to_owned()),
                files: vec![],
                repo: None,
                expand: false,
            },
            corpus(),
            &mut diagnostics,
        )
        .expect("route succeeds");
        assert!(matches!(route.output, Output::Route(_)));
        assert_eq!(route.empty_note.as_deref(), Some("no guidelines found"));
        assert_eq!(diagnostics, Vec::<String>::new());
    }
}
