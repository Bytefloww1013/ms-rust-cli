use std::io::{self, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser};
use ms_rust_cli::cli::{Cli, Command};
use ms_rust_cli::commands::{agents, info, list, route, search, show, topics};
use ms_rust_cli::corpus::corpus;
use ms_rust_cli::error::CliError;

fn main() -> ExitCode {
    let Cli { json, command } = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return clap_exit(&error),
    };
    if json && matches!(&command, Command::Info(args) if args.license) {
        let mut root = Cli::command();
        root.build();
        let info = root
            .find_subcommand_mut("info")
            .expect("info subcommand is defined in Cli");
        return clap_exit(&info.error(
            clap::error::ErrorKind::ArgumentConflict,
            "the argument '--license' cannot be used with '--json'",
        ));
    }

    let result = match &command {
        Command::Topics(args) => topics::run(args, corpus()),
        Command::List(args) => list::run(args, corpus()),
        Command::Show(args) => show::run(args, corpus()),
        Command::Search(args) => search::run(args, corpus()),
        Command::Agents(args) => agents::run(args),
        Command::Info(args) => info::run(args),
        Command::Route(args) => route::run(args, corpus()),
    };

    match result.and_then(|output| output.render(json)) {
        Ok(rendered) if !json && rendered.is_empty() => {
            write_stderr(&empty_output_note(&command));
            ExitCode::SUCCESS
        }
        Ok(rendered) => write_output(&rendered),
        Err(error) => report_error(&error),
    }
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
        // `search::run` returns a no-hits error instead of an empty `Output::Search`.
        Command::Search(_) => "no guidelines match".to_owned(),
        Command::Agents(_) => "no agent instructions found".to_owned(),
        Command::Info(_) => "no tool information found".to_owned(),
        Command::Route(_) => "no guidelines found".to_owned(),
    }
}

fn write_output(rendered: &str) -> ExitCode {
    match write_stdout(rendered) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            write_stderr(&format!("failed to write output: {error}"));
            ExitCode::from(1)
        }
    }
}

fn write_stdout(rendered: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{rendered}")?;
    stdout.flush()
}

/// Writes one line to stderr and ignores a closed or full stream.
///
/// `eprintln!` panics when stderr is gone, which would replace the intended
/// exit code with a panic code.
fn write_stderr(message: &str) {
    let mut stderr = io::stderr().lock();
    let _ignored = writeln!(stderr, "{message}").and_then(|()| stderr.flush());
}

fn report_error(error: &CliError) -> ExitCode {
    write_stderr(&error.to_string());
    ExitCode::from(error.exit_code())
}

fn clap_exit(error: &clap::Error) -> ExitCode {
    let code = u8::try_from(error.exit_code()).unwrap_or(2);
    if error.print().is_err() {
        return ExitCode::from(2);
    }
    ExitCode::from(code)
}
