use std::io::{self, Write};
use std::process::ExitCode;

use ms_rust_cli::runner;

fn main() -> ExitCode {
    let outcome = runner::run(std::env::args_os().skip(1));
    for line in &outcome.stderr {
        write_stderr(line);
    }
    match write_stdout(&outcome.stdout) {
        Ok(()) => ExitCode::from(outcome.exit_code),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            write_stderr(&format!("failed to write output: {error}"));
            ExitCode::from(1)
        }
    }
}

fn write_stdout(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

/// Writes one line to stderr and ignores a closed stream so `eprintln!` cannot panic.
fn write_stderr(message: &str) {
    let mut stderr = io::stderr().lock();
    let _ignored = writeln!(stderr, "{message}").and_then(|()| stderr.flush());
}
