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
        Some("check") if args.len() > 1 => {
            let entry = std::path::PathBuf::from(&args[1]);
            let roots = vec![vanta::sema::load::Root { prefix: "std".into(), dir: vanta::paths::stdlib_dir(), package: "std".into(), entry: None }, vanta::sema::load::Root { prefix: String::new(), dir: entry.parent().unwrap_or(std::path::Path::new(".")).to_path_buf(), package: "main".into(), entry: None }];
            let options = vanta::sema::Options { roots, entry, package: "main".into(), target: Default::default(), display_base: None, extra_entries: Vec::new(), require_main: true };
            let (program, diags, sources) = vanta::sema::analyze(&options);
            for d in &diags.list {
                eprint!("{}", d.render(&sources, &term));
            }
            if let (Some(mut program), Some(out)) = (program, args.get(2)) {
                let opts = vanta::codegen::CgOptions { debug: true, contracts: true, line_directives: true, test: false, freestanding: false, library: false };
                let o = vanta::codegen::generate(&mut program, &opts);
                std::fs::write(out, o.c_source).unwrap();
            }
            ExitCode::from(if diags.has_errors() { 1 } else { 0 })
        }
        _ => {
            println!("vanta {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
    }
}
