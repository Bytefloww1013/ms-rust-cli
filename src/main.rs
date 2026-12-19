use std::process::ExitCode;

use clap::Parser;
use ms_rust_cli::cli::{Cli, Command};
use ms_rust_cli::commands::{list, show, topics};
use ms_rust_cli::corpus::corpus;

fn main() -> ExitCode {
    let Cli { json, command } = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return clap_exit(&error),
    };

    let result = match command {
        Command::Topics(args) => topics::run(&args, corpus()),
        Command::List(args) => list::run(&args, corpus()),
        Command::Show(args) => show::run(&args, corpus()),
    };

    match result.and_then(|output| output.render(json)) {
        Ok(rendered) => {
            println!("{rendered}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(error.exit_code())
        }
    }
}

fn clap_exit(error: &clap::Error) -> ExitCode {
    let code = u8::try_from(error.exit_code()).unwrap_or(2);
    if error.print().is_err() {
        return ExitCode::from(2);
    }
    ExitCode::from(code)
}
