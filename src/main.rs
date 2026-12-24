use std::env;
use std::process::ExitCode;

use vanta::pkg;
use vanta::term::{OutputOptions, Term};

fn main() -> ExitCode {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let options = match OutputOptions::extract(&mut args) {
        Ok(options) => options,
        Err(message) => {
            Term::new(&OutputOptions::default()).error(&message);
            return ExitCode::from(2);
        }
    };
    let term = Term::new(&options);
    match args.first().map(String::as_str) {
        Some(command) if pkg::commands::is_command(command) => {
            match pkg::commands::run(command, &args[1..], &term) {
                Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
                Err(error) => {
                    error.report(&term);
                    ExitCode::from(error.exit_code() as u8)
                }
            }
        }
        _ => {
            println!("vanta {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
    }
}
