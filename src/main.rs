#![forbid(unsafe_code)]

use std::path::Path;
use std::{env, process};

const USAGE: &str = "Vanta 0.1.0\n\nUsage: vanta run <file.vanta> [arguments...]\n       vanta build <file.vanta> -o <executable>";

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let result = match arguments.as_slice() {
        [command, source, rest @ ..] if command == "run" => {
            let rest = rest.iter().cloned().map(|arg| arg.into_string()).collect();
            match rest {
                Ok(args) => vanta::run_file(Path::new(source), args),
                Err(_) => {
                    eprintln!("Vanta program arguments must be UTF-8");
                    process::exit(2);
                }
            }
        }
        [command, source, flag, output] if command == "build" && flag == "-o" => {
            vanta::build_file(Path::new(source), Path::new(output)).map(|()| 0)
        }
        _ => {
            eprintln!("{USAGE}");
            process::exit(2);
        }
    };
    match result {
        Ok(code) => process::exit(code),
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    }
}
