//! notestack: a command-line note stack with priority-ordered notes per work
//! session. See README.md for usage.

mod cli;
mod commands;
mod error;
mod json;
mod model;
mod output;
mod store;

use std::process::ExitCode;

use clap::{CommandFactory, Parser};

fn main() -> ExitCode {
    let cli = cli::Cli::parse();
    let stray = cli.stray_top_level_options();
    if !stray.is_empty() {
        cli::Cli::command()
            .error(
                clap::error::ErrorKind::ArgumentConflict,
                format!(
                    "{} cannot be used with a subcommand; put options after the subcommand",
                    stray.join(", ")
                ),
            )
            .exit();
    }
    match commands::run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error::AppError::Reported) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
