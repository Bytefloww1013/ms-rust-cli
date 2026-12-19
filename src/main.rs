use std::io::{self, Write};
use std::process::ExitCode;

use clap::Parser;
use ms_rust_cli::cli::{Cli, Command};
use ms_rust_cli::commands::{list, show, topics};
use ms_rust_cli::corpus::corpus;
use ms_rust_cli::error::CliError;

fn main() -> ExitCode {
    let Cli { json, command } = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return clap_exit(&error),
    };

    let result = match &command {
        Command::Topics(args) => topics::run(args, corpus()),
        Command::List(args) => list::run(args, corpus()),
        Command::Show(args) => show::run(args, corpus()),
    };

    match result.and_then(|output| output.render(json)) {
        Ok(rendered) if !json && rendered.is_empty() => {
            eprintln!("{}", empty_output_note(&command));
            ExitCode::SUCCESS
        }
        Ok(rendered) => write_output(&rendered),
        Err(error) => report_error(&error),
    }
}

fn empty_output_note(command: &Command) -> String {
    match command {
        Command::Topics(_) => "no guidelines found".to_owned(),
        Command::List(args) => args.topic.as_deref().map_or_else(
            || "no guidelines found".to_owned(),
            |topic| format!("no guidelines in topic {topic}"),
        ),
        Command::Show(args) => match args.targets.as_slice() {
            [target] => format!("no guidelines in topic {target}"),
            [] => "no guidelines found".to_owned(),
            targets => format!("no guidelines in topics {}", targets.join(", ")),
        },
    }
}

fn write_output(rendered: &str) -> ExitCode {
    match write_stdout(rendered) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("failed to write output: {error}");
            ExitCode::from(1)
        }
    }
}

fn write_stdout(rendered: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{rendered}")?;
    stdout.flush()
}

fn report_error(error: &CliError) -> ExitCode {
    eprintln!("{error}");
    ExitCode::from(error.exit_code())
}

fn clap_exit(error: &clap::Error) -> ExitCode {
    let code = u8::try_from(error.exit_code()).unwrap_or(2);
    if error.print().is_err() {
        return ExitCode::from(2);
    }
    ExitCode::from(code)
}
