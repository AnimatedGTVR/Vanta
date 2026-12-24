//! The `vanta` command line.

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use crate::build::{self, BuildError, Kind, Request};
use crate::pkg;
use crate::pkg::manifest::{BuildTarget, Manifest, Profile};
use crate::term::{JsonValue, OutputOptions, Term, Tone, format_duration, format_size, json_line};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const COMMANDS: &[(&str, &str)] = &[
    ("build", "Compile the current project or a .va file"),
    ("run", "Build and run the program"),
    ("check", "Check the program for errors without generating code"),
    ("test", "Build and run the tests"),
    ("fmt", "Format Vanta source files"),
    ("doc", "Generate HTML documentation"),
    ("lsp", "Start the language server (stdio)"),
    ("tui", "Open the interactive project view"),
    ("version", "Print the version"),
    ("help", "Show help for a command"),
];

/// The compiler runs on a thread with a large stack: deeply nested (but
/// legal) programs recurse deeply, and the Windows main thread has only 1 MiB.
/// The memory is reserved, not committed, until it is used.
pub const STACK_SIZE: usize = 256 * 1024 * 1024;

pub fn main() -> ExitCode {
    match std::thread::Builder::new().name("vanta".into()).stack_size(STACK_SIZE).spawn(main_inner) {
        Ok(h) => h.join().unwrap_or(ExitCode::from(101)),
        Err(_) => main_inner(),
    }
}

fn main_inner() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let options = match OutputOptions::extract(&mut args) {
        Ok(o) => o,
        Err(message) => {
            Term::new(&OutputOptions::default()).error(&message);
            return ExitCode::from(2);
        }
    };
    let term = Term::new(&options);
    let code = run(&args, &term);
    ExitCode::from(code.clamp(0, 255) as u8)
}

fn run(args: &[String], term: &Term) -> i32 {
    let Some(cmd) = args.first().map(String::as_str) else {
        print_help(term);
        return 0;
    };
    let rest = &args[1..];
    // Arguments after `--` belong to the program (`vanta run -- --help`).
    if rest.iter().take_while(|a| *a != "--").any(|a| a == "--help" || a == "-h") {
        return help(Some(cmd), term);
    }
    match cmd {
        "build" => cmd_build(rest, term),
        "run" => cmd_run(rest, term),
        "check" => cmd_check(rest, term),
        "test" => cmd_test(rest, term),
        "fmt" => crate::fmt::command(rest, term),
        "doc" => crate::doc::command(rest, term),
        "lsp" => crate::lsp::run(),
        "tui" => crate::tui::command(rest, term),
        "version" | "--version" | "-V" => {
            if term.json {
                json_line(&[
                    ("name", JsonValue::Str("vanta")),
                    ("version", JsonValue::Str(VERSION)),
                    ("host", JsonValue::Str(&build::target_name(BuildTarget::Native))),
                ]);
            } else {
                println!("vanta {VERSION} ({})", build::target_name(BuildTarget::Native));
            }
            0
        }
        "help" | "--help" | "-h" => help(rest.first().map(String::as_str), term),
        c if pkg::commands::is_command(c) => match pkg::commands::run(c, rest, term) {
            Ok(code) => code,
            Err(e) => {
                e.report(term);
                e.exit_code()
            }
        },
        other => {
            let names: Vec<&str> = COMMANDS.iter().map(|c| c.0).chain(pkg::commands::COMMANDS.iter().map(|c| c.0)).collect();
            term.error(&format!("unknown command `{other}`"));
            if let Some(s) = crate::diag::suggest(other, names.iter().copied()) {
                eprintln!("  = help: did you mean `vanta {s}`?");
            } else {
                eprintln!("  = help: run `vanta help` to list the commands");
            }
            2
        }
    }
}

fn print_help(term: &Term) {
    println!("{}", term.bold(&format!("vanta {VERSION}")));
    println!("The Vanta compiler, package manager and tools.\n");
    println!("{}", term.bold("Usage:"));
    println!("  vanta <command> [options]\n");
    println!("{}", term.bold("Build commands:"));
    for (n, d) in COMMANDS {
        println!("  {n:<10} {d}");
    }
    println!("\n{}", term.bold("Package commands:"));
    for (n, d) in pkg::commands::COMMANDS {
        println!("  {n:<10} {d}");
    }
    println!("\n{}", term.bold("Global options:"));
    println!("  -q, --quiet        Print only errors");
    println!("  -v, --verbose      Print every step");
    println!("      --color=WHEN   auto, always or never (NO_COLOR is honored)");
    println!("      --plain        No color, no Unicode, no animation");
    println!("      --json         Machine-readable output, one JSON object per line");
    println!("\nRun `vanta help <command>` for the options of a command.");
}

fn help(cmd: Option<&str>, term: &Term) -> i32 {
    let text = match cmd {
        None => {
            print_help(term);
            return 0;
        }
        Some("build") => BUILD_HELP,
        Some("run") => {
            "vanta run [build options] [file.va] [-- program arguments]\n\nBuilds the program and runs it. Arguments after `--` are passed to the program.\nThe exit status is the program's exit status."
        }
        Some("check") => "vanta check [file.va]\n\nRuns the parser, type checker and ownership checker without generating code.",
        Some("test") => {
            "vanta test [filter] [--release]\n\nCompiles `test \"name\" [ ... ]` blocks from src/ and tests/*.va and runs each test in its\nown process. A filter runs only tests whose names contain it."
        }
        Some("fmt") => {
            "vanta fmt [--check] [files or directories]\n\nFormats .va files in place (default: src/, tests/ and examples/ of the project).\nWith --check, lists files that would change and exits with status 1."
        }
        Some("doc") => "vanta doc [--out DIR]\n\nGenerates HTML documentation from `///` comments into build/doc.",
        Some("lsp") => {
            "vanta lsp\n\nRuns the language server over stdin/stdout. It reports diagnostics and provides\ngo-to-definition for top-level items in the same file, document symbols and\nformatting."
        }
        Some("tui") => {
            "vanta tui\n\nAn interactive view of the project: build, test and inspect diagnostics.\nRequires an interactive terminal; it refuses to start in CI or when output is piped."
        }
        Some("version") => "vanta version\n\nPrints the compiler version and host target.",
        Some(c) => match pkg::commands::help(c) {
            Some(t) => t,
            None => {
                term.error(&format!("no help for `{c}`"));
                return 2;
            }
        },
    };
    println!("{text}");
    0
}

const BUILD_HELP: &str = "vanta build [options] [file.va | project dir]

Options:
  --release            Optimized build (profile `release`)
  --profile NAME       Use a profile from vanta.toml
  --target TARGET      native, x86_64-linux, x86_64-windows, aarch64-linux, freestanding
  --lib                Build a static library (.a / .lib)
  --shared             Build a shared library (.so / .dll)
  --emit-c             Keep the generated C file next to the output
  --cc PATH            The C compiler to use (also VANTA_CC)
  --offline            Do not access the network
  --locked             Fail if vanta.lock would change

Output goes to build/<target>/<profile>/.";

struct Flags {
    path: Option<PathBuf>,
    profile: Option<String>,
    release: bool,
    target: BuildTarget,
    lib: bool,
    shared: bool,
    emit_c: bool,
    cc: Option<String>,
    offline: bool,
    locked: bool,
    positional: Vec<String>,
    passthrough: Vec<String>,
}

fn parse_flags(args: &[String], term: &Term) -> Option<Flags> {
    let mut f = Flags {
        path: None,
        profile: None,
        release: false,
        target: BuildTarget::Native,
        lib: false,
        shared: false,
        emit_c: false,
        cc: None,
        offline: false,
        locked: false,
        positional: Vec::new(),
        passthrough: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut value = |name: &str| -> Option<String> {
            if let Some(v) = a.strip_prefix(&format!("{name}=")) {
                return Some(v.to_string());
            }
            i += 1;
            match args.get(i) {
                Some(v) => Some(v.clone()),
                None => {
                    term.error(&format!("`{name}` needs a value"));
                    None
                }
            }
        };
        match a.as_str() {
            "--" => {
                f.passthrough = args[i + 1..].to_vec();
                break;
            }
            "--release" => f.release = true,
            "--lib" => f.lib = true,
            "--shared" => f.shared = true,
            "--emit-c" => f.emit_c = true,
            "--offline" => f.offline = true,
            "--locked" => f.locked = true,
            _ if a == "--profile" || a.starts_with("--profile=") => f.profile = Some(value("--profile")?),
            _ if a == "--cc" || a.starts_with("--cc=") => f.cc = Some(value("--cc")?),
            _ if a == "--target" || a.starts_with("--target=") => {
                let t = value("--target")?;
                match BuildTarget::parse(&t) {
                    Some(bt) => f.target = bt,
                    None => {
                        term.error(&format!("unknown target `{t}`"));
                        eprintln!("  = help: supported targets: {}", BuildTarget::NAMES.join(", "));
                        return None;
                    }
                }
            }
            _ if a.starts_with('-') => {
                term.error(&format!("unknown option `{a}`"));
                return None;
            }
            _ => {
                if f.path.is_none() && (a.ends_with(".va") || std::path::Path::new(a).is_dir()) {
                    f.path = Some(PathBuf::from(a));
                } else {
                    f.positional.push(a.clone());
                }
            }
        }
        i += 1;
    }
    Some(f)
}

fn profile_for(f: &Flags, manifest: Option<&Manifest>, term: &Term) -> Option<Profile> {
    let name = f.profile.clone().unwrap_or_else(|| if f.release { "release".into() } else { "debug".into() });
    match manifest {
        Some(m) => match m.profile(&name) {
            Some(p) => Some(p),
            None => {
                term.error(&format!("profile `{name}` is not defined in vanta.toml"));
                None
            }
        },
        None => match name.as_str() {
            "debug" => Some(Profile::debug_defaults()),
            "release" => Some(Profile::release_defaults()),
            _ => {
                term.error(&format!("profile `{name}` needs a vanta.toml"));
                None
            }
        },
    }
}

fn request(f: &Flags, kind: Kind, check_only: bool, term: &Term) -> Option<Request> {
    let path = f.path.clone().unwrap_or_else(|| PathBuf::from("."));
    let manifest = if path.extension().is_some_and(|e| e == "va") { None } else { Manifest::find(&path).ok() };
    if manifest.is_none() && path.extension().is_none_or(|e| e != "va") {
        term.error("no vanta.toml found in this directory or its parents");
        eprintln!("  = help: run `vanta new <name>` to create a project, or pass a .va file");
        return None;
    }
    let mut target = f.target;
    if target == BuildTarget::Native {
        if let Some(m) = &manifest {
            target = m.build.target;
        }
    }
    let profile = profile_for(f, manifest.as_ref(), term)?;
    Some(Request { path, profile, target, kind, offline: f.offline, locked: f.locked, cc: f.cc.clone(), emit_c: f.emit_c, check_only })
}

/// Prints diagnostics; returns (errors, warnings).
fn report(outcome: &build::Outcome, term: &Term) -> (usize, usize) {
    for d in &outcome.diagnostics.list {
        if term.json {
            println!("{}", d.to_json(&outcome.sources));
        } else if !(term.quiet() && !d.is_error()) {
            eprint!("{}", d.render(&outcome.sources, term));
        }
    }
    (outcome.diagnostics.error_count(), outcome.diagnostics.warning_count())
}

fn report_error(e: BuildError, term: &Term) -> i32 {
    match e {
        BuildError::Diagnostics(o) => {
            let (errors, warnings) = report(&o, term);
            if !term.json {
                let w = if warnings > 0 { format!(", {warnings} warning{}", if warnings == 1 { "" } else { "s" }) } else { String::new() };
                term.error(&format!("could not compile `{}` ({errors} error{}{w})", o.name, if errors == 1 { "" } else { "s" }));
            }
            1
        }
        BuildError::Package(p) => {
            p.report(term);
            p.exit_code()
        }
        BuildError::Message(m, help) => {
            if let Some(rest) = m.strip_prefix("error[V0901]: ") {
                eprintln!("{}: {rest}", term.paint(Tone::Bad, true, "error[V0901]"));
            } else {
                term.error(&m);
            }
            if let Some(h) = help {
                eprintln!("  = help: {h}");
            }
            1
        }
    }
}

fn do_build(f: &Flags, kind: Kind, term: &Term) -> Result<build::Outcome, i32> {
    term.header("");
    let req = request(f, kind, false, term).ok_or(2)?;
    let started = Instant::now();
    let label = match req.path.extension() {
        Some(_) => req.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        None => Manifest::find(&req.path).map(|m| format!("{} v{}", m.package.name, m.package.version)).unwrap_or_default(),
    };
    term.status(Tone::Accent, "Compiling", &label);
    match build::build(&req, term) {
        Ok(o) => {
            let (_, warnings) = report(&o, term);
            let elapsed = format_duration(started.elapsed());
            let mut extra = String::new();
            if warnings > 0 {
                extra = format!(" ({warnings} warning{})", if warnings == 1 { "" } else { "s" });
            }
            let what = if o.up_to_date { "(up to date)".to_string() } else { format!("in {elapsed}") };
            term.status(Tone::Good, "Finished", &format!("{} [{}] {what}{extra}", req.profile.name, o.target_name));
            if let Some(a) = &o.artifact {
                let size = std::fs::metadata(a).map(|m| format_size(m.len())).unwrap_or_default();
                term.detail(&format!("{} ({size})", pkg::display_path(a)));
                if term.json {
                    json_line(&[
                        ("event", JsonValue::Str("finished")),
                        ("artifact", JsonValue::Str(&a.to_string_lossy())),
                        ("profile", JsonValue::Str(&req.profile.name)),
                        ("target", JsonValue::Str(&o.target_name)),
                    ]);
                }
            }
            Ok(o)
        }
        Err(e) => Err(report_error(e, term)),
    }
}

fn cmd_build(args: &[String], term: &Term) -> i32 {
    let Some(f) = parse_flags(args, term) else { return 2 };
    let kind = if f.shared {
        Kind::SharedLib
    } else if f.lib {
        Kind::StaticLib
    } else {
        // A library package builds a static library by default.
        let path = f.path.clone().unwrap_or_else(|| PathBuf::from("."));
        match Manifest::find(&path) {
            Ok(m) if m.is_lib() && path.extension().is_none() => Kind::StaticLib,
            _ => Kind::Executable,
        }
    };
    match do_build(&f, kind, term) {
        Ok(_) => 0,
        Err(c) => c,
    }
}

fn cmd_run(args: &[String], term: &Term) -> i32 {
    let Some(f) = parse_flags(args, term) else { return 2 };
    let o = match do_build(&f, Kind::Executable, term) {
        Ok(o) => o,
        Err(c) => return c,
    };
    let Some(exe) = o.artifact else { return 1 };
    let mut program_args = f.positional.clone();
    program_args.extend(f.passthrough.iter().cloned());
    term.status(
        Tone::Accent,
        "Running",
        &format!("{}{}", pkg::display_path(&exe), if program_args.is_empty() { String::new() } else { format!(" {}", program_args.join(" ")) }),
    );
    match Command::new(&exe).args(&program_args).status() {
        Ok(s) => match s.code() {
            Some(code) => code,
            None => {
                let signal = exit_signal(&s);
                term.error(&format!("`{}` was killed by {}", pkg::display_path(&exe), signal_name(signal)));
                128 + signal.unwrap_or(0)
            }
        },
        Err(e) => {
            term.error(&format!("cannot run `{}`: {e}", exe.display()));
            1
        }
    }
}

#[cfg(unix)]
fn exit_signal(s: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    s.signal()
}

#[cfg(not(unix))]
fn exit_signal(_: &std::process::ExitStatus) -> Option<i32> {
    None
}

fn signal_name(signal: Option<i32>) -> String {
    match signal {
        Some(11) => "signal 11 (SIGSEGV: invalid memory access, often a stack overflow from deep recursion)".into(),
        Some(6) => "signal 6 (SIGABRT)".into(),
        Some(9) => "signal 9 (SIGKILL)".into(),
        Some(n) => format!("signal {n}"),
        None => "a signal".into(),
    }
}

fn cmd_check(args: &[String], term: &Term) -> i32 {
    let Some(f) = parse_flags(args, term) else { return 2 };
    let Some(req) = request(&f, Kind::Executable, true, term) else { return 2 };
    term.header("");
    let started = Instant::now();
    term.status(Tone::Accent, "Checking", &req.path.display().to_string());
    match build::build(&req, term) {
        Ok(o) => {
            let (_, warnings) = report(&o, term);
            let w = if warnings > 0 { format!(" with {warnings} warning{}", if warnings == 1 { "" } else { "s" }) } else { String::new() };
            term.status(
                Tone::Good,
                "Finished",
                &format!("checked {} modules, {} functions in {}{w}", o.modules, o.functions, format_duration(started.elapsed())),
            );
            0
        }
        Err(e) => report_error(e, term),
    }
}

fn cmd_test(args: &[String], term: &Term) -> i32 {
    let Some(f) = parse_flags(args, term) else { return 2 };
    let filter = f.positional.first().cloned();
    let o = match do_build(&f, Kind::Test, term) {
        Ok(o) => o,
        Err(c) => return c,
    };
    let Some(exe) = o.artifact else { return 1 };
    let selected: Vec<(usize, &String)> = o.tests.iter().enumerate().filter(|(_, n)| filter.as_ref().is_none_or(|fl| n.contains(fl.as_str()))).collect();
    if selected.is_empty() {
        term.status(Tone::Warn, "Tests", if o.tests.is_empty() { "no tests found" } else { "no tests match the filter" });
        return 0;
    }
    term.status(Tone::Accent, "Running", &format!("{} test{}", selected.len(), if selected.len() == 1 { "" } else { "s" }));
    let started = Instant::now();
    let (mut passed, mut failed) = (0, 0);
    for (i, name) in &selected {
        let t = Instant::now();
        let out = Command::new(&exe).arg("--run").arg(i.to_string()).stdin(Stdio::null()).output();
        let dur = format_duration(t.elapsed());
        match out {
            Ok(o) if o.status.success() => {
                passed += 1;
                if term.json {
                    json_line(&[("event", JsonValue::Str("test")), ("name", JsonValue::Str(name)), ("result", JsonValue::Str("pass"))]);
                }
                term.tag_line(Tone::Good, "PASS", &format!("{name} {}", term.dim(&dur)));
            }
            Ok(o) => {
                failed += 1;
                if term.json {
                    json_line(&[
                        ("event", JsonValue::Str("test")),
                        ("name", JsonValue::Str(name)),
                        ("result", JsonValue::Str("fail")),
                        ("output", JsonValue::Str(&String::from_utf8_lossy(&o.stderr))),
                    ]);
                }
                term.tag_line(Tone::Bad, "FAIL", &format!("{name} {}", term.dim(&dur)));
                let err = String::from_utf8_lossy(&o.stderr);
                for line in err.lines().take(20) {
                    term.detail(line);
                }
                if o.status.code().is_none() {
                    term.detail(&format!("the test was killed by {}", signal_name(exit_signal(&o.status))));
                }
            }
            Err(e) => {
                failed += 1;
                term.tag_line(Tone::Bad, "FAIL", &format!("{name}: cannot run the test binary: {e}"));
            }
        }
    }
    term.blank();
    term.summary("Result", &format!("{passed} passed, {failed} failed in {}", format_duration(started.elapsed())));
    if term.json {
        json_line(&[("event", JsonValue::Str("summary")), ("passed", JsonValue::Num(passed as f64)), ("failed", JsonValue::Num(failed as f64))]);
    }
    if failed > 0 { 1 } else { 0 }
}
