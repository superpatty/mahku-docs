//! The `mahku` binary: parses arguments and hands off to the library.

use std::process::ExitCode;

use mahku_docs::cli::{self, Command};

fn main() -> ExitCode {
    match cli::parse(std::env::args_os().skip(1)) {
        Ok(Command::Run(options)) => match mahku_docs::application(options).run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{}: {error}", cli::BIN_NAME);
                ExitCode::FAILURE
            }
        },
        Ok(Command::Help) => {
            print!("{}", cli::help());
            ExitCode::SUCCESS
        }
        Ok(Command::Version) => {
            println!("{}", cli::version());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", cli::usage_error(&error));
            ExitCode::from(2)
        }
    }
}
