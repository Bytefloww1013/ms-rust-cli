use ms_rust_cli::runner::{self, CliOutcome};

/// Run `msrust` in-process with arguments excluding the program name.
pub fn run(args: &[&str]) -> CliOutcome {
    runner::run(args.iter().copied())
}

/// Return stdout text as written by the binary.
pub fn stdout(output: &CliOutcome) -> String {
    output.stdout.clone()
}

/// Join stderr diagnostic lines into the text printed by the binary.
pub fn stderr(output: &CliOutcome) -> String {
    if output.stderr.is_empty() {
        String::new()
    } else {
        let mut text = output.stderr.join("\n");
        text.push('\n');
        text
    }
}
