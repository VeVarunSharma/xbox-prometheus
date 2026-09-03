mod protocol;
mod watchdog;
mod worker;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.iter().any(|argument| argument == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let result: Result<(), String> = if arguments.iter().any(|argument| argument == "--watchdog") {
        watchdog::run_watchdog().map_err(|error| error.to_string())
    } else {
        worker::run_worker(worker::WorkerOptions {
            simulate: arguments.iter().any(|argument| argument == "--simulate"),
            dry_run: arguments.iter().any(|argument| argument == "--dry-run"),
        })
        .map_err(|error| error.to_string())
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("controller helper failed: {error}");
            ExitCode::FAILURE
        }
    }
}
