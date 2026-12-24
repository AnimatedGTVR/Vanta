//! The package-management subcommands of `vanta`.
//!
//! The CLI calls [`run`] with the subcommand name and its arguments (global
//! output flags such as `--json` already removed and applied to the [`Term`]).
//! Every command has its own `--help`, rejects unknown flags with a
//! suggestion, prints human output on stderr through [`Term`], and with
//! `--json` prints one stable JSON object per line on stdout instead.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::config::{Overrides, Settings, UserConfig};
use super::git::{self, GitCache};
use super::lock::{LOCK_FILE, Lockfile};
use super::manifest::{self, MANIFEST_FILE, Manifest, TARGET_OSES};
use super::registry::{Registry, SRCLIB};
use super::resolve::{Resolution, ResolveOptions, resolve, short_source};
use super::semver::VersionReq;
use super::toml;
use super::{
    PkgError, canonical, did_you_mean, display_path, module_name, plural, redact_url,
    relative_path, slash_path, validate_name,
};
use crate::term::{JsonValue, Term, Tone, format_size, json_line};

/// The package-management subcommands and their one-line summaries.
pub const COMMANDS: &[(&str, &str)] = &[
    ("new", "Create a new project in a new directory"),
    ("init", "Create a project in the current directory"),
    ("add", "Add dependencies to vanta.toml"),
    ("remove", "Remove dependencies from vanta.toml"),
    (
        "install",
        "Resolve, fetch and verify dependencies; write vanta.lock",
    ),
    (
        "update",
        "Update locked dependencies to the newest compatible versions",
    ),
    ("lock", "Resolve dependencies and write vanta.lock"),
    ("list", "Show the dependency tree"),
    (
        "search",
        "Search the bundled source library and configured registries",
    ),
    (
        "vendor",
        "Copy dependencies into vendor/ for offline builds",
    ),
    (
        "clean",
        "Remove build output (and with --cache, the package cache)",
    ),
];

/// Whether `name` is a package-management subcommand.
pub fn is_command(name: &str) -> bool {
    COMMANDS.iter().any(|(c, _)| *c == name)
}

/// Runs a package-management subcommand. Returns the process exit code.
pub fn run(command: &str, args: &[String], term: &Term) -> Result<i32, PkgError> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{}", help(command).ok_or_else(|| unknown_command(command))?);
        return Ok(0);
    }
    match command {
        "new" => cmd_new(args, term),
        "init" => cmd_init(args, term),
        "add" => cmd_add(args, term),
        "remove" => cmd_remove(args, term),
        "install" => cmd_install(args, term, Mode::Install),
        "update" => cmd_install(args, term, Mode::Update),
        "lock" => cmd_install(args, term, Mode::Lock),
        "list" => cmd_list(args, term),
        "search" => cmd_search(args, term),
        "vendor" => cmd_vendor(args, term),
        "clean" => cmd_clean(args, term),
        _ => Err(unknown_command(command)),
    }
}

fn unknown_command(command: &str) -> PkgError {
    let names: Vec<&str> = COMMANDS.iter().map(|(c, _)| *c).collect();
    let err = PkgError::usage(format!("unknown package command `{command}`"));
    match did_you_mean(command, &names) {
        Some(s) => err.with_help(format!("did you mean `vanta {s}`?")),
        None => err.with_help(format!("package commands: {}", names.join(", "))),
    }
}

/// The `--help` text of a command.
pub fn help(command: &str) -> Option<&'static str> {
    Some(match command {
        "new" => {
            "Create a new Vanta project in a new directory.

Usage: vanta new <path> [--lib] [--name <name>]

Arguments:
  <path>           Directory to create; its last component is the package name

Options:
  --lib            Create a library (src/lib.va) instead of an application
  --name <name>    Use a package name different from the directory name
  -h, --help       Show this help
"
        }
        "init" => {
            "Create a Vanta project in the current directory.

Usage: vanta init [--lib] [--name <name>]

Existing files are kept; only missing ones are created. Fails if vanta.toml
already exists.

Options:
  --lib            Create a library (src/lib.va) instead of an application
  --name <name>    Package name (default: the directory name)
  -h, --help       Show this help
"
        }
        "add" => {
            "Add dependencies to vanta.toml, then resolve and lock them.

Usage: vanta add <name>[@<requirement>]... [options]

Without a source option the package comes from a registry (srclib unless
--registry is given); with no requirement the newest version is recorded.

Examples:
  vanta add vector                 newest vector from srclib
  vanta add vector@^0.2            a version requirement
  vanta add --path ../geometry     a local project (name read from its vanta.toml)
  vanta add net --git https://example.com/net.git --tag v1.0.0

Options:
  --path <dir>        Add a path dependency
  --git <url>         Add a git dependency (https, ssh, file or a local path)
  --tag <tag>         Git tag to use
  --branch <branch>   Git branch to follow
  --rev <commit>      Git commit to use
  --registry <name>   Registry to use instead of srclib
  --dev               Add to [dev-dependencies]
  --target <os>       Add to [target.<os>.dependencies] (linux, windows, macos, freestanding)
  --offline           Do not use the network
  -h, --help          Show this help
"
        }
        "remove" => {
            "Remove dependencies from vanta.toml and update vanta.lock.

Usage: vanta remove <name>... [--dev] [--target <os>]

Options:
  --dev            Remove from [dev-dependencies]
  --target <os>    Remove from [target.<os>.dependencies]
  --offline        Do not use the network
  -h, --help       Show this help
"
        }
        "install" => {
            "Resolve, fetch and verify every dependency and write vanta.lock.

Usage: vanta install [--offline] [--locked]

Locked versions are kept while they still satisfy vanta.toml. Every registry
and git package is checked against its SHA-256 checksum.

Options:
  --offline        Use only the package cache, srclib and vendor/
  --locked         Fail if vanta.lock would change (for CI)
  -h, --help       Show this help
"
        }
        "update" => {
            "Update dependencies to the newest versions vanta.toml allows.

Usage: vanta update [<name>...] [--offline]

Without names every dependency is updated; otherwise only the named ones.

Options:
  --offline        Use only the package cache, srclib and vendor/
  -h, --help       Show this help
"
        }
        "lock" => {
            "Resolve dependencies and write vanta.lock.

Usage: vanta lock [--offline]

Options:
  --offline        Use only the package cache, srclib and vendor/
  -h, --help       Show this help
"
        }
        "list" => {
            "Show the dependency tree with versions and sources.

Usage: vanta list [--target <os>] [--offline] [--locked]

Options:
  --target <os>    Show the dependencies used on another OS (default: this one)
  --offline        Use only the package cache, srclib and vendor/
  --locked         Fail if vanta.lock would change
  -h, --help       Show this help
"
        }
        "search" => {
            "Search for packages by name or description.

Usage: vanta search <query> [--registry <name>] [--offline]

Searches the source library bundled with the toolchain (srclib) and the
registries configured in config.toml. Vanta has no public online registry.

Options:
  --registry <name>  Search only this registry
  --offline          Use cached registry indexes only
  -h, --help         Show this help
"
        }
        "vendor" => {
            "Copy every registry and git dependency into vendor/<name>-<version>/.

Usage: vanta vendor [--offline]

When vendor/ holds the locked version of a package, vanta uses it instead of
the registry or the network (its checksum is still verified). Commit vendor/
and vanta.lock to build without network access.

Options:
  --offline        Use only the package cache, srclib and vendor/
  -h, --help       Show this help
"
        }
        "clean" => {
            "Remove the project's build output.

Usage: vanta clean [--cache]

Options:
  --cache          Also delete the package cache (<vanta home>/cache)
  -h, --help       Show this help
"
        }
        _ => return None,
    })
}

/// Strict flag parsing shared by the commands.
struct Parsed {
    positionals: Vec<String>,
    flags: Vec<String>,
    values: Vec<(String, String)>,
}

impl Parsed {
    fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    fn value(&self, flag: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(f, _)| f == flag)
            .map(|(_, v)| v.as_str())
    }
}

fn parse_args(
    command: &str,
    args: &[String],
    switches: &[&str],
    valued: &[&str],
) -> Result<Parsed, PkgError> {
    let mut parsed = Parsed {
        positionals: Vec::new(),
        flags: Vec::new(),
        values: Vec::new(),
    };
    let mut i = 0;
    let mut only_positionals = false;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if only_positionals || !arg.starts_with('-') || arg == "-" {
            parsed.positionals.push(arg.clone());
            continue;
        }
        if arg == "--" {
            only_positionals = true;
            continue;
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) => (f, Some(v.to_string())),
            None => (arg.as_str(), None),
        };
        if switches.contains(&flag) {
            if inline.is_some() {
                return Err(PkgError::usage(format!("`{flag}` does not take a value")));
            }
            parsed.flags.push(flag.to_string());
        } else if valued.contains(&flag) {
            let value = match inline {
                Some(v) => v,
                None => {
                    let v = args
                        .get(i)
                        .filter(|v| !v.starts_with("--"))
                        .ok_or_else(|| {
                            PkgError::usage(format!("`{flag}` needs a value"))
                                .with_help(format!("see `vanta {command} --help`"))
                        })?;
                    i += 1;
                    v.clone()
                }
            };
            if value.is_empty() {
                return Err(PkgError::usage(format!("`{flag}` needs a non-empty value")));
            }
            parsed.values.push((flag.to_string(), value));
        } else {
            let all: Vec<&str> = switches.iter().chain(valued.iter()).copied().collect();
            let err = PkgError::usage(format!("unknown option `{flag}` for `vanta {command}`"));
            return Err(match did_you_mean(flag, &all) {
                Some(s) => err.with_help(format!("did you mean `{s}`?")),
                None => err.with_help(format!("see `vanta {command} --help`")),
            });
        }
    }
    Ok(parsed)
}

fn no_positionals(command: &str, parsed: &Parsed) -> Result<(), PkgError> {
    match parsed.positionals.first() {
        Some(p) => Err(
            PkgError::usage(format!("unexpected argument `{p}` for `vanta {command}`"))
                .with_help(format!("see `vanta {command} --help`")),
        ),
        None => Ok(()),
    }
}

fn current_dir() -> Result<PathBuf, PkgError> {
    env::current_dir().map_err(|e| PkgError::io("cannot read the current directory", e))
}

fn write_file(path: &Path, contents: &str) -> Result<(), PkgError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| PkgError::io(format!("cannot create `{}`", parent.display()), e))?;
    }
    fs::write(path, contents)
        .map_err(|e| PkgError::io(format!("cannot write `{}`", path.display()), e))
}

fn finished(term: &Term, message: &str) {
    term.blank();
    term.status(Tone::Good, "Finished", message);
}

// ---------------------------------------------------------------------------
// new / init
// ---------------------------------------------------------------------------

fn cmd_new(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("new", args, &["--lib", "--bin"], &["--name"])?;
    let path = match parsed.positionals.as_slice() {
        [p] => PathBuf::from(p),
        [] => {
            return Err(PkgError::usage("`vanta new` needs a project name")
                .with_help("for example `vanta new hello`"));
        }
        [_, extra, ..] => return Err(PkgError::usage(format!("unexpected argument `{extra}`"))),
    };
    let dir = current_dir()?.join(&path);
    let name = match parsed.value("--name") {
        Some(n) => n.to_string(),
        None => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    validate_name(&name).map_err(|e| {
        PkgError::usage(format!("invalid package name: {e}"))
            .with_help("package names use a-z, 0-9, `_` and `-`, and start with a letter; pass `--name <name>` to choose one")
    })?;
    if dir.exists() {
        let empty = fs::read_dir(&dir)
            .map(|mut d| d.next().is_none())
            .unwrap_or(false);
        if !empty {
            return Err(
                PkgError::msg(format!("`{}` already exists", path.display())).with_help(format!(
                    "choose another name, or run `vanta init` inside `{}`",
                    path.display()
                )),
            );
        }
    }
    let lib = parsed.has("--lib");
    term.header("New project");
    let created = create_project(&dir, &name, lib)?;
    report_created(term, &dir, &name, lib, &created, Some(&path));
    Ok(0)
}

fn cmd_init(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("init", args, &["--lib", "--bin"], &["--name"])?;
    no_positionals("init", &parsed)?;
    let dir = current_dir()?;
    if dir.join(MANIFEST_FILE).exists() {
        return Err(PkgError::msg("vanta.toml already exists in this directory")
            .with_help("this is already a Vanta project; use `vanta add` to add dependencies"));
    }
    let name = match parsed.value("--name") {
        Some(n) => n.to_string(),
        None => dir
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase().replace([' ', '.'], "-"))
            .unwrap_or_default(),
    };
    validate_name(&name).map_err(|e| {
        PkgError::usage(format!(
            "cannot use the directory name as the package name: {e}"
        ))
        .with_help("pass `--name <name>`")
    })?;
    let lib = parsed.has("--lib");
    term.header("New project");
    let created = create_project(&dir, &name, lib)?;
    report_created(term, &dir, &name, lib, &created, None);
    Ok(0)
}

fn report_created(
    term: &Term,
    dir: &Path,
    name: &str,
    lib: bool,
    created: &[String],
    path: Option<&Path>,
) {
    let kind = if lib { "library" } else { "application" };
    if term.json {
        let files: Vec<String> = created
            .iter()
            .map(|f| crate::term::json_escape(f))
            .collect();
        let files = format!("[{}]", files.join(","));
        let dir_text = dir.display().to_string();
        json_line(&[
            ("event", JsonValue::Str("created")),
            ("name", JsonValue::Str(name)),
            ("kind", JsonValue::Str(if lib { "lib" } else { "bin" })),
            ("path", JsonValue::Str(&dir_text)),
            ("files", JsonValue::Raw(&files)),
        ]);
        return;
    }
    let location = path.map_or_else(
        || "the current directory".to_string(),
        |p| format!("{}/", p.display()),
    );
    term.status(
        Tone::Good,
        "Created",
        &format!("{kind} `{name}` in {location}"),
    );
    if !created.is_empty() {
        term.detail(&created.join(", "));
    }
    term.blank();
    let run = if lib { "vanta test" } else { "vanta run" };
    match path {
        Some(p) => term.detail(&format!("next: cd {} && {run}", p.display())),
        None => term.detail(&format!("next: {run}")),
    }
}

/// Creates the project files that do not exist yet; returns what was created.
fn create_project(dir: &Path, name: &str, lib: bool) -> Result<Vec<String>, PkgError> {
    let module = module_name(name);
    let mut files: Vec<(&str, String)> = vec![(MANIFEST_FILE, manifest::template(name, lib))];
    files.push((LOCK_FILE, Lockfile::default().to_toml()));
    let description = if lib {
        "A Vanta library."
    } else {
        "A Vanta application."
    };
    let usage = if lib {
        "```sh\nvanta build\nvanta test\n```\n".to_string()
    } else {
        "```sh\nvanta run\nvanta test\n```\n".to_string()
    };
    files.push((
        "README.md",
        format!("# {name}\n\n{description}\n\n## Usage\n\n{usage}"),
    ));
    if lib {
        files.push((
            "src/lib.va",
            format!("module {module}\n\n/// Adds two numbers.\npublic func add(a, b: i32) -> i32 = a + b\n"),
        ));
        files.push((
            "tests/main_test.va",
            format!("module {module}_test\n\nuse {module}\n\ntest \"add\" [\n    assert {module}.add(2, 3) == 5\n]\n"),
        ));
    } else {
        files.push((
            "src/main.va",
            format!(
                "module {module}\n\nuse std.io\n\nfunc main() -> i32 [\n    io.print(\"Hello from {name}!\")\n    return 0\n]\n"
            ),
        ));
        files.push((
            "tests/main_test.va",
            format!(
                "module {module}_test\n\ntest \"arithmetic works\" [\n    assert 1 + 1 == 2\n]\n"
            ),
        ));
    }
    files.push(("examples/.gitkeep", String::new()));
    files.push(("assets/.gitkeep", String::new()));

    let mut created = Vec::new();
    fs::create_dir_all(dir)
        .map_err(|e| PkgError::io(format!("cannot create `{}`", dir.display()), e))?;
    for (rel, contents) in &files {
        let path = dir.join(rel);
        if path.exists() {
            continue;
        }
        // An existing examples/ or assets/ with content needs no placeholder.
        if rel.ends_with(".gitkeep")
            && let Some(parent) = path.parent()
            && fs::read_dir(parent).is_ok_and(|mut d| d.next().is_some())
        {
            continue;
        }
        write_file(&path, contents)?;
        created.push(rel.to_string());
    }
    let gitignore = dir.join(".gitignore");
    match fs::read_to_string(&gitignore) {
        Ok(text) => {
            if !text
                .lines()
                .any(|l| matches!(l.trim(), "/build/" | "/build" | "build/" | "build"))
            {
                let mut f = fs::OpenOptions::new()
                    .append(true)
                    .open(&gitignore)
                    .map_err(|e| PkgError::io("cannot update .gitignore", e))?;
                let sep = if text.is_empty() || text.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                writeln!(f, "{sep}/build/")
                    .map_err(|e| PkgError::io("cannot update .gitignore", e))?;
            }
        }
        Err(_) => {
            write_file(&gitignore, "/build/\n")?;
            created.push(".gitignore".into());
        }
    }
    git_init(dir);
    Ok(created)
}

/// `git init` the project unless it is already inside a repository or git is
/// not installed. Failures are ignored: a repository is a convenience.
fn git_init(dir: &Path) {
    let inside = git::git()
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match inside {
        Ok(out) if out.status.success() => {}
        Ok(_) => {
            let _ = git::git()
                .args(["init", "--quiet"])
                .current_dir(dir)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        Err(_) => {}
    }
}

// ---------------------------------------------------------------------------
// add / remove
// ---------------------------------------------------------------------------

fn dependency_table(parsed: &Parsed) -> Result<(Vec<String>, String), PkgError> {
    let dev = parsed.has("--dev");
    match parsed.value("--target") {
        Some(_) if dev => Err(PkgError::usage("`--dev` and `--target` cannot be combined")),
        Some(os) => {
            if !TARGET_OSES.contains(&os) {
                let err = PkgError::usage(format!("unknown target operating system `{os}`"));
                return Err(match did_you_mean(os, TARGET_OSES) {
                    Some(s) => err.with_help(format!("did you mean `{s}`?")),
                    None => err.with_help(format!("supported: {}", TARGET_OSES.join(", "))),
                });
            }
            Ok((
                vec!["target".into(), os.into(), "dependencies".into()],
                format!("[target.{os}.dependencies]"),
            ))
        }
        None if dev => Ok((vec!["dev-dependencies".into()], "[dev-dependencies]".into())),
        None => Ok((vec!["dependencies".into()], "[dependencies]".into())),
    }
}

fn load_project() -> Result<Manifest, PkgError> {
    Manifest::find(&current_dir()?)
}

fn offline_setting(parsed: &Parsed, manifest: Option<&Manifest>) -> Result<bool, PkgError> {
    let overrides = Overrides {
        offline: Some(parsed.has("--offline")),
        ..Overrides::default()
    };
    Ok(Settings::resolve(&overrides, manifest)?.offline.value)
}

fn cmd_add(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args(
        "add",
        args,
        &["--dev", "--offline"],
        &[
            "--path",
            "--git",
            "--tag",
            "--branch",
            "--rev",
            "--registry",
            "--target",
        ],
    )?;
    let manifest = load_project()?;
    let offline = offline_setting(&parsed, Some(&manifest))?;
    let (table, table_label) = dependency_table(&parsed)?;
    let path = parsed.value("--path");
    let git_url = parsed.value("--git");
    let registry = parsed.value("--registry");
    let refs: Vec<(&str, &str)> = ["--tag", "--branch", "--rev"]
        .into_iter()
        .filter_map(|f| parsed.value(f).map(|v| (f, v)))
        .collect();
    if [path.is_some(), git_url.is_some(), registry.is_some()]
        .iter()
        .filter(|b| **b)
        .count()
        > 1
    {
        return Err(PkgError::usage(
            "use only one of `--path`, `--git` and `--registry`",
        ));
    }
    if git_url.is_none() && !refs.is_empty() {
        return Err(PkgError::usage(format!(
            "`{}` needs `--git <url>`",
            refs[0].0
        )));
    }
    if refs.len() > 1 {
        return Err(PkgError::usage(
            "use only one of `--tag`, `--branch` and `--rev`",
        ));
    }
    let mut specs: Vec<(String, Option<(String, VersionReq)>)> = Vec::new();
    for spec in &parsed.positionals {
        let (name, req) = match spec.split_once('@') {
            Some((n, r)) => {
                let req = VersionReq::parse(r).map_err(|e| {
                    PkgError::usage(format!("invalid version requirement in `{spec}`: {e}"))
                })?;
                (n, Some((r.trim().to_string(), req)))
            }
            None => (spec.as_str(), None),
        };
        validate_name(name).map_err(|e| PkgError::usage(format!("invalid package name: {e}")))?;
        if name == manifest.package.name {
            return Err(PkgError::usage(format!(
                "`{name}` is this package; it cannot depend on itself"
            )));
        }
        specs.push((name.to_string(), req));
    }
    if (path.is_some() || git_url.is_some()) && specs.len() > 1 {
        return Err(PkgError::usage(
            "`--path` and `--git` add one dependency at a time",
        ));
    }
    if specs.is_empty() && path.is_none() {
        return Err(
            PkgError::usage("`vanta add` needs at least one package name")
                .with_help("for example `vanta add vector` or `vanta add --path ../mylib`"),
        );
    }
    if git_url.is_some() && specs.is_empty() {
        return Err(PkgError::usage(
            "`--git` needs the package name: `vanta add <name> --git <url>`",
        ));
    }

    term.header("Packages");
    let cwd = current_dir()?;
    let mut entries: Vec<(String, String, String)> = Vec::new(); // name, inline value, description
    if let Some(p) = path {
        let abs =
            canonical(&cwd.join(p)).map_err(|_| PkgError::msg(format!("`{p}` does not exist")))?;
        let dep = Manifest::load(&abs.join(MANIFEST_FILE)).map_err(|e| match e {
            PkgError::Failed { .. } => {
                PkgError::msg(format!("`{p}` is not a Vanta project (no vanta.toml)"))
            }
            other => other,
        })?;
        let (name, req) = match specs.pop() {
            Some((n, r)) => (n, r),
            None => (dep.package.name.clone(), None),
        };
        if dep.package.name != name {
            return Err(PkgError::msg(format!(
                "the project at `{p}` is `{}`, not `{name}`",
                dep.package.name
            ))
            .with_help(format!("run `vanta add --path {p}` to use its own name")));
        }
        if name == manifest.package.name {
            return Err(PkgError::usage("a package cannot depend on itself"));
        }
        let rel = slash_path(&relative_path(&manifest.dir, &abs));
        let mut value = format!("{{ path = {}", toml::format_string(&rel));
        if let Some((text, req)) = &req {
            if !req.matches(&dep.package.version) {
                return Err(PkgError::msg(format!(
                    "`{name}` at `{p}` is version {}, which does not match `{text}`",
                    dep.package.version
                )));
            }
            value.push_str(&format!(", version = {}", toml::format_string(text)));
        }
        value.push_str(" }");
        entries.push((
            name.clone(),
            value,
            format!("{name} v{} (path {rel})", dep.package.version),
        ));
    } else if let Some(url) = git_url {
        git::validate_url(url).map_err(|e| {
            PkgError::usage(format!("unsupported git URL: {e}")).with_help(git::URL_HELP)
        })?;
        let (name, req) = specs.pop().expect("checked above");
        let mut value = format!("{{ git = {}", toml::format_string(url));
        if let Some((flag, r)) = refs.first() {
            git::validate_ref(r).map_err(|e| PkgError::usage(format!("invalid `{flag}`: {e}")))?;
            value.push_str(&format!(", {} = {}", &flag[2..], toml::format_string(r)));
        }
        if let Some((text, _)) = &req {
            value.push_str(&format!(", version = {}", toml::format_string(text)));
        }
        value.push_str(" }");
        entries.push((
            name.clone(),
            value,
            format!("{name} (git {})", redact_url(url)),
        ));
    } else {
        let registry_name = registry.unwrap_or(SRCLIB);
        let user = UserConfig::load()?;
        let cache = user
            .cache_dir
            .clone()
            .unwrap_or_else(|| crate::paths::vanta_home().join("cache"));
        let mut git_cache = GitCache::new(&cache, offline);
        let mut reg = if registry_name == SRCLIB {
            Registry::srclib()
        } else {
            let config = user.registries.get(registry_name).ok_or_else(|| {
                PkgError::msg(format!("unknown registry `{registry_name}`")).with_help(format!(
                    "configure it in {} under [registries.{registry_name}]",
                    user.path.display()
                ))
            })?;
            Registry::open(config, &mut git_cache, term)?
        };
        for (name, req) in &specs {
            let versions = reg.versions(name)?;
            let usable: Vec<_> = versions.iter().filter(|v| !v.yanked).collect();
            if usable.is_empty() {
                let mut err = PkgError::msg(format!(
                    "package `{name}` was not found in registry `{registry_name}`"
                ));
                err = err.with_help(if registry_name == SRCLIB {
                    "srclib is the source library bundled with the toolchain; `vanta search <query>` lists it. Use --path or --git for other packages".to_string()
                } else {
                    "`vanta search <query>` lists the packages of configured registries".to_string()
                });
                return Err(err);
            }
            let (text, chosen) = match req {
                Some((text, req)) => {
                    let Some(v) = usable.iter().rev().find(|v| req.matches(&v.version)) else {
                        let list: Vec<String> =
                            usable.iter().map(|v| v.version.to_string()).collect();
                        return Err(PkgError::msg(format!(
                            "no version of `{name}` in `{registry_name}` matches `{text}`"
                        ))
                        .with_help(format!("available versions: {}", list.join(", "))));
                    };
                    (text.clone(), v.version.clone())
                }
                None => {
                    let v = usable
                        .iter()
                        .rev()
                        .find(|v| !v.version.is_prerelease())
                        .unwrap_or(usable.last().expect("not empty"));
                    (v.version.to_string(), v.version.clone())
                }
            };
            let mut value = format!("{{ version = {}", toml::format_string(&text));
            if registry_name != SRCLIB {
                value.push_str(&format!(
                    ", registry = {}",
                    toml::format_string(registry_name)
                ));
            }
            value.push_str(" }");
            entries.push((
                name.clone(),
                value,
                format!("{name} v{chosen} ({registry_name})"),
            ));
        }
    }

    let original = fs::read_to_string(&manifest.path)
        .map_err(|e| PkgError::io(format!("cannot read `{}`", manifest.path.display()), e))?;
    let table_refs: Vec<&str> = table.iter().map(String::as_str).collect();
    let mut text = original.clone();
    for (name, value, _) in &entries {
        text = toml::upsert_entry(&text, &table_refs, name, value)
            .map_err(|e| PkgError::msg(format!("cannot edit vanta.toml: {}", e.message)))?;
    }
    let edited = Manifest::parse(&text, &manifest.path)?;
    for (name, _, description) in &entries {
        term.status(
            Tone::Accent,
            "Adding",
            &format!("{description} to {table_label}"),
        );
        if term.json {
            json_line(&[
                ("event", JsonValue::Str("added")),
                ("name", JsonValue::Str(name)),
                ("table", JsonValue::Str(&table_label)),
            ]);
        }
    }
    write_file(&manifest.path, &text)?;
    let options = ResolveOptions {
        offline,
        include_dev: true,
        ..ResolveOptions::default()
    };
    match resolve(&edited, &options, term) {
        Ok(resolution) => {
            report_packages(term, &resolution);
            finished(
                term,
                &format!("added {}", plural(entries.len(), "dependency")),
            );
            json_finished(term, "add", &resolution);
            Ok(0)
        }
        Err(e) => {
            let _ = fs::write(&manifest.path, &original);
            term.warning("vanta.toml was restored because the dependencies could not be resolved");
            Err(e)
        }
    }
}

fn cmd_remove(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("remove", args, &["--dev", "--offline"], &["--target"])?;
    if parsed.positionals.is_empty() {
        return Err(PkgError::usage(
            "`vanta remove` needs at least one package name",
        ));
    }
    let manifest = load_project()?;
    let offline = offline_setting(&parsed, Some(&manifest))?;
    let (table, table_label) = dependency_table(&parsed)?;
    let table_refs: Vec<&str> = table.iter().map(String::as_str).collect();
    let original = fs::read_to_string(&manifest.path)
        .map_err(|e| PkgError::io(format!("cannot read `{}`", manifest.path.display()), e))?;
    let mut text = original.clone();
    for name in &parsed.positionals {
        match toml::remove_entry(&text, &table_refs, name)
            .map_err(|e| PkgError::msg(format!("cannot edit vanta.toml: {}", e.message)))?
        {
            Some(t) => text = t,
            None => {
                let elsewhere = if manifest.dependencies.iter().any(|d| &d.name == name) {
                    Some("it is in [dependencies]".to_string())
                } else if manifest.dev_dependencies.iter().any(|d| &d.name == name) {
                    Some("it is in [dev-dependencies]; add `--dev`".to_string())
                } else {
                    manifest
                        .targets
                        .iter()
                        .find(|(_, t)| t.dependencies.iter().any(|d| &d.name == name))
                        .map(|(os, _)| {
                            format!("it is in [target.{os}.dependencies]; add `--target {os}`")
                        })
                };
                let err = PkgError::msg(format!("`{name}` is not in {table_label}"));
                return Err(match elsewhere {
                    Some(h) => err.with_help(h),
                    None => err,
                });
            }
        }
    }
    let edited = Manifest::parse(&text, &manifest.path)?;
    term.header("Packages");
    for name in &parsed.positionals {
        term.status(
            Tone::Warn,
            "Removing",
            &format!("{name} from {table_label}"),
        );
        if term.json {
            json_line(&[
                ("event", JsonValue::Str("removed")),
                ("name", JsonValue::Str(name)),
                ("table", JsonValue::Str(&table_label)),
            ]);
        }
    }
    write_file(&manifest.path, &text)?;
    let options = ResolveOptions {
        offline,
        include_dev: true,
        ..ResolveOptions::default()
    };
    match resolve(&edited, &options, term) {
        Ok(resolution) => {
            finished(
                term,
                &format!("removed {}", plural(parsed.positionals.len(), "dependency")),
            );
            json_finished(term, "remove", &resolution);
            Ok(0)
        }
        Err(e) => {
            let _ = fs::write(&manifest.path, &original);
            term.warning("vanta.toml was restored because the dependencies could not be resolved");
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// install / update / lock
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Install,
    Update,
    Lock,
}

fn report_packages(term: &Term, resolution: &Resolution) {
    if !term.json {
        return;
    }
    for p in &resolution.lockfile.packages {
        let version = p.version.to_string();
        json_line(&[
            ("event", JsonValue::Str("package")),
            ("name", JsonValue::Str(&p.name)),
            ("version", JsonValue::Str(&version)),
            ("source", JsonValue::Str(&p.source)),
            (
                "checksum",
                JsonValue::Str(p.checksum.as_deref().unwrap_or("")),
            ),
        ]);
    }
}

fn json_finished(term: &Term, command: &str, resolution: &Resolution) {
    if !term.json {
        return;
    }
    let changes: Vec<String> = resolution
        .changes
        .iter()
        .map(|c| {
            let old = c.old.as_ref().map_or("null".to_string(), |(v, _)| {
                crate::term::json_escape(&v.to_string())
            });
            let new = c.new.as_ref().map_or("null".to_string(), |(v, _)| {
                crate::term::json_escape(&v.to_string())
            });
            format!(
                "{{\"name\":{},\"old\":{old},\"new\":{new}}}",
                crate::term::json_escape(&c.name)
            )
        })
        .collect();
    let changes = format!("[{}]", changes.join(","));
    json_line(&[
        ("event", JsonValue::Str("finished")),
        ("command", JsonValue::Str(command)),
        (
            "packages",
            JsonValue::Int(resolution.lockfile.packages.len() as i64),
        ),
        ("lock_changed", JsonValue::Bool(resolution.lock_changed)),
        ("changes", JsonValue::Raw(&changes)),
    ]);
}

fn cmd_install(args: &[String], term: &Term, mode: Mode) -> Result<i32, PkgError> {
    let (command, switches): (&str, &[&str]) = match mode {
        Mode::Install => ("install", &["--offline", "--locked"]),
        Mode::Update => ("update", &["--offline"]),
        Mode::Lock => ("lock", &["--offline"]),
    };
    let parsed = parse_args(command, args, switches, &[])?;
    if mode != Mode::Update {
        no_positionals(command, &parsed)?;
    }
    let manifest = load_project()?;
    let options = ResolveOptions {
        offline: offline_setting(&parsed, Some(&manifest))?,
        locked: parsed.has("--locked"),
        include_dev: true,
        update: (mode == Mode::Update).then(|| parsed.positionals.clone()),
        ..ResolveOptions::default()
    };
    term.header("Packages");
    let resolution = resolve(&manifest, &options, term)?;
    report_packages(term, &resolution);
    let count = resolution.lockfile.packages.len();
    let message = match mode {
        Mode::Install if count == 0 => "no dependencies to install".to_string(),
        Mode::Install => format!("{} installed", plural(count, "package")),
        Mode::Update => {
            let updated = resolution.changes.len();
            if updated == 0 {
                "dependencies are up to date".to_string()
            } else {
                format!("{} changed", plural(updated, "package"))
            }
        }
        Mode::Lock if resolution.lock_changed => {
            format!("vanta.lock written ({})", plural(count, "package"))
        }
        Mode::Lock => format!("vanta.lock is up to date ({})", plural(count, "package")),
    };
    finished(term, &message);
    json_finished(term, command, &resolution);
    Ok(0)
}

// ---------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------

fn cmd_list(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("list", args, &["--offline", "--locked"], &["--target"])?;
    no_positionals("list", &parsed)?;
    let manifest = load_project()?;
    let target_os = match parsed.value("--target") {
        Some(os) if TARGET_OSES.contains(&os) => os.to_string(),
        Some(os) => {
            return Err(
                PkgError::usage(format!("unknown target operating system `{os}`"))
                    .with_help(format!("supported: {}", TARGET_OSES.join(", "))),
            );
        }
        None => crate::paths::host_os().to_string(),
    };
    let quiet_term = Term {
        verbosity: crate::term::Verbosity::Quiet,
        ..term.clone()
    };
    let options = ResolveOptions {
        offline: offline_setting(&parsed, Some(&manifest))?,
        locked: parsed.has("--locked"),
        include_dev: true,
        target_os,
        update: None,
    };
    let resolution = resolve(&manifest, &options, &quiet_term)?;
    let lock_sources: std::collections::HashMap<&str, &str> = resolution
        .lockfile
        .packages
        .iter()
        .map(|p| (p.name.as_str(), p.source.as_str()))
        .collect();
    let dev: Vec<&str> = manifest
        .dev_dependencies
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    let mut out = String::new();
    if term.json {
        let version = manifest.package.version.to_string();
        json_line(&[
            ("event", JsonValue::Str("root")),
            ("name", JsonValue::Str(&manifest.package.name)),
            ("version", JsonValue::Str(&version)),
            ("path", JsonValue::Str(&manifest.dir.display().to_string())),
        ]);
    } else {
        out.push_str(&format!(
            "{} v{} ({})\n",
            term.bold(&manifest.package.name),
            manifest.package.version,
            display_path(&manifest.dir)
        ));
    }
    let mut shown = std::collections::HashSet::new();
    let ctx = TreeContext {
        resolution: &resolution,
        sources: &lock_sources,
        dev: &dev,
        term,
    };
    let root_deps = resolution.root.dependencies.clone();
    ctx.children(
        &manifest.package.name,
        &root_deps,
        "",
        1,
        &mut shown,
        &mut out,
        true,
    );
    if !term.json {
        print!("{out}");
        if root_deps.is_empty() {
            println!("{}", term.dim("(no dependencies)"));
        }
    }
    Ok(0)
}

struct TreeContext<'a> {
    resolution: &'a Resolution,
    sources: &'a std::collections::HashMap<&'a str, &'a str>,
    dev: &'a [&'a str],
    term: &'a Term,
}

impl TreeContext<'_> {
    #[allow(clippy::too_many_arguments)]
    fn children(
        &self,
        parent: &str,
        names: &[String],
        prefix: &str,
        depth: usize,
        shown: &mut std::collections::HashSet<String>,
        out: &mut String,
        root: bool,
    ) {
        let (branch, last, pipe, space) = if self.term.unicode {
            ("├── ", "└── ", "│   ", "    ")
        } else {
            ("|-- ", "`-- ", "|   ", "    ")
        };
        let mut names: Vec<&String> = names.iter().collect();
        names.sort();
        names.dedup();
        for (i, name) in names.iter().enumerate() {
            let Some(pkg) = self.resolution.package(name) else {
                continue;
            };
            let is_last = i + 1 == names.len();
            let source = self
                .sources
                .get(name.as_str())
                .map_or_else(String::new, |s| short_source(s));
            let repeated = !shown.insert(name.to_string()) && !pkg.dependencies.is_empty();
            let is_dev = root && self.dev.contains(&name.as_str());
            if self.term.json {
                let version = pkg.version.to_string();
                json_line(&[
                    ("event", JsonValue::Str("dependency")),
                    ("name", JsonValue::Str(name)),
                    ("version", JsonValue::Str(&version)),
                    (
                        "source",
                        JsonValue::Str(self.sources.get(name.as_str()).copied().unwrap_or("")),
                    ),
                    ("parent", JsonValue::Str(parent)),
                    ("depth", JsonValue::Int(depth as i64)),
                    ("dev", JsonValue::Bool(is_dev)),
                ]);
            } else {
                out.push_str(&format!(
                    "{prefix}{}{name} v{} {}{}{}\n",
                    if is_last { last } else { branch },
                    pkg.version,
                    self.term.dim(&format!("({source})")),
                    if is_dev {
                        self.term.dim(" [dev]")
                    } else {
                        String::new()
                    },
                    if repeated {
                        self.term.dim(" (*)")
                    } else {
                        String::new()
                    },
                ));
            }
            if !repeated {
                let next = format!("{prefix}{}", if is_last { space } else { pipe });
                self.children(name, &pkg.dependencies, &next, depth + 1, shown, out, false);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// search
// ---------------------------------------------------------------------------

fn cmd_search(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("search", args, &["--offline"], &["--registry"])?;
    let query = match parsed.positionals.as_slice() {
        [q] => q.to_lowercase(),
        [] => return Err(PkgError::usage("`vanta search` needs a search term")),
        _ => {
            return Err(PkgError::usage("`vanta search` takes one search term")
                .with_help("quote a phrase: vanta search \"linear algebra\""));
        }
    };
    let manifest = Manifest::find(&current_dir()?).ok();
    let settings = Settings::resolve(
        &Overrides {
            offline: Some(parsed.has("--offline")),
            ..Overrides::default()
        },
        manifest.as_ref(),
    )?;
    let mut git_cache = GitCache::new(&settings.cache_dir, settings.offline.value);
    let mut names: Vec<String> = vec![SRCLIB.to_string()];
    names.extend(settings.user.registries.keys().cloned());
    if let Some(only) = parsed.value("--registry") {
        if !names.iter().any(|n| n == only) {
            return Err(PkgError::msg(format!("unknown registry `{only}`"))
                .with_help(format!("known registries: {}", names.join(", "))));
        }
        names.retain(|n| n == only);
    }
    term.header("Search");
    let mut results = Vec::new();
    let mut searched = Vec::new();
    for name in &names {
        let registry = if name == SRCLIB {
            Ok(Registry::srclib())
        } else {
            Registry::open(&settings.user.registries[name], &mut git_cache, term)
        };
        let mut registry = match registry {
            Ok(r) => r,
            Err(e) => {
                term.warning(&format!("skipping registry `{name}`: {e}"));
                continue;
            }
        };
        match registry.latest_of_all() {
            Ok(packages) => {
                for p in packages {
                    let description = p.description.clone().unwrap_or_default();
                    if p.name.contains(&query) || description.to_lowercase().contains(&query) {
                        results.push((
                            name.clone(),
                            p.name.clone(),
                            p.version.to_string(),
                            description,
                        ));
                    }
                }
                searched.push(name.clone());
            }
            Err(e) => term.warning(&format!("skipping registry `{name}`: {e}")),
        }
    }
    term.status(
        Tone::Accent,
        "Searched",
        &format!(
            "{} ({})",
            searched.join(", "),
            "Vanta has no public online registry; srclib is bundled with the toolchain"
        ),
    );
    if term.json {
        for (registry, name, version, description) in &results {
            json_line(&[
                ("event", JsonValue::Str("result")),
                ("registry", JsonValue::Str(registry)),
                ("name", JsonValue::Str(name)),
                ("version", JsonValue::Str(version)),
                ("description", JsonValue::Str(description)),
            ]);
        }
        json_line(&[
            ("event", JsonValue::Str("finished")),
            ("command", JsonValue::Str("search")),
            ("results", JsonValue::Int(results.len() as i64)),
        ]);
        return Ok(0);
    }
    term.blank();
    if results.is_empty() {
        term.status(
            Tone::Warn,
            "No match",
            &format!("no package matches `{query}`"),
        );
        return Ok(0);
    }
    let name_w = results.iter().map(|r| r.1.len()).max().unwrap_or(0);
    let ver_w = results.iter().map(|r| r.2.len() + 1).max().unwrap_or(0);
    let mut stdout = std::io::stdout().lock();
    for (registry, name, version, description) in &results {
        let _ = writeln!(
            stdout,
            "{:name_w$}  {:ver_w$}  {}{}",
            term.bold(name),
            format!("v{version}"),
            description,
            term.dim(&format!("  ({registry})")),
            name_w = name_w + if term.color { 8 } else { 0 },
        );
    }
    finished(term, &format!("{} found", plural(results.len(), "package")));
    Ok(0)
}

// ---------------------------------------------------------------------------
// vendor
// ---------------------------------------------------------------------------

fn copy_package(from: &Path, to: &Path) -> Result<(), PkgError> {
    let files = super::sha256::package_files(from)
        .map_err(|e| PkgError::msg(format!("cannot read `{}`: {e}", from.display())))?;
    for (rel, path) in files {
        let dest = to.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| PkgError::io(format!("cannot create `{}`", parent.display()), e))?;
        }
        fs::copy(&path, &dest)
            .map_err(|e| PkgError::io(format!("cannot copy `{}`", path.display()), e))?;
    }
    Ok(())
}

fn cmd_vendor(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("vendor", args, &["--offline"], &[])?;
    no_positionals("vendor", &parsed)?;
    let manifest = load_project()?;
    let options = ResolveOptions {
        offline: offline_setting(&parsed, Some(&manifest))?,
        include_dev: true,
        ..ResolveOptions::default()
    };
    term.header("Vendor");
    let resolution = resolve(&manifest, &options, term)?;
    let vendor = manifest.dir.join("vendor");
    let mut wanted = std::collections::HashSet::new();
    let mut copied = 0;
    for pkg in &resolution.all_packages {
        if pkg.source.starts_with("path+") {
            continue;
        }
        let dir_name = format!("{}-{}", pkg.name, pkg.version);
        let dest = vendor.join(&dir_name);
        wanted.insert(dir_name.clone());
        let same_dir = canonical(&dest).ok() == canonical(&pkg.dir).ok();
        if same_dir
            || (dest.is_dir()
                && super::sha256::package_checksum(&dest).ok().as_deref() == Some(&pkg.checksum))
        {
            term.verbose_status("Fresh", &dir_name);
            continue;
        }
        if dest.exists() {
            fs::remove_dir_all(&dest)
                .map_err(|e| PkgError::io(format!("cannot replace `{}`", dest.display()), e))?;
        }
        copy_package(&pkg.dir, &dest)?;
        let sum = super::sha256::package_checksum(&dest)
            .map_err(|e| PkgError::msg(format!("cannot hash `{}`: {e}", dest.display())))?;
        if sum != pkg.checksum {
            let _ = fs::remove_dir_all(&dest);
            return Err(PkgError::msg(format!(
                "the vendored copy of `{} v{}` does not match its checksum ({sum} != {})",
                pkg.name, pkg.version, pkg.checksum
            )));
        }
        term.status(
            Tone::Accent,
            "Vendoring",
            &format!("{} v{}", pkg.name, pkg.version),
        );
        if term.json {
            let version = pkg.version.to_string();
            json_line(&[
                ("event", JsonValue::Str("vendored")),
                ("name", JsonValue::Str(&pkg.name)),
                ("version", JsonValue::Str(&version)),
                ("path", JsonValue::Str(&dest.display().to_string())),
            ]);
        }
        copied += 1;
    }
    let mut removed = 0;
    if let Ok(entries) = fs::read_dir(&vendor) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if !wanted.contains(&name)
                && path.join(MANIFEST_FILE).is_file()
                && entry.file_type().is_ok_and(|t| t.is_dir())
            {
                fs::remove_dir_all(&path)
                    .map_err(|e| PkgError::io(format!("cannot remove `{}`", path.display()), e))?;
                term.status(
                    Tone::Warn,
                    "Removing",
                    &format!("vendor/{name} (no longer a dependency)"),
                );
                removed += 1;
            }
        }
    }
    let total = wanted.len();
    if term.json {
        json_line(&[
            ("event", JsonValue::Str("finished")),
            ("command", JsonValue::Str("vendor")),
            ("packages", JsonValue::Int(total as i64)),
            ("copied", JsonValue::Int(copied)),
            ("removed", JsonValue::Int(removed)),
        ]);
        return Ok(0);
    }
    if total == 0 {
        finished(term, "nothing to vendor (no registry or git dependencies)");
    } else {
        finished(term, &format!("{} in vendor/", plural(total, "package")));
        term.detail("vanta uses vendor/ automatically; commit it with vanta.lock to build offline");
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// clean
// ---------------------------------------------------------------------------

fn dir_size(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            match entry.file_type() {
                Ok(t) if t.is_dir() => total += dir_size(&entry.path()),
                Ok(t) if t.is_file() => total += entry.metadata().map_or(0, |m| m.len()),
                _ => {}
            }
        }
    }
    total
}

fn cmd_clean(args: &[String], term: &Term) -> Result<i32, PkgError> {
    let parsed = parse_args("clean", args, &["--cache"], &[])?;
    no_positionals("clean", &parsed)?;
    let cache = parsed.has("--cache");
    let manifest = match load_project() {
        Ok(m) => Some(m),
        Err(e) if !cache => return Err(e),
        Err(_) => None,
    };
    term.header("Clean");
    let mut targets: Vec<(String, PathBuf)> = Vec::new();
    if let Some(m) = &manifest {
        let out = m.output_dir();
        // Never delete outside the project, whatever `output` says.
        if let (Ok(real), Ok(root)) = (canonical(&out), canonical(&m.dir))
            && (!real.starts_with(&root) || real == root)
        {
            return Err(PkgError::msg(format!(
                "refusing to delete `{}`: it is not a directory inside the project",
                out.display()
            )));
        }
        targets.push(("build".into(), out));
    }
    if cache {
        let settings = Settings::resolve(&Overrides::default(), manifest.as_ref())?;
        targets.push(("cache".into(), settings.cache_dir));
    }
    let mut freed = 0;
    for (kind, path) in &targets {
        if !path.exists() {
            term.status(
                Tone::Dim,
                "Skipping",
                &format!("{} (does not exist)", display_path(path)),
            );
            continue;
        }
        let size = dir_size(path);
        term.status(
            Tone::Warn,
            "Removing",
            &format!("{} ({})", display_path(path), format_size(size)),
        );
        fs::remove_dir_all(path)
            .map_err(|e| PkgError::io(format!("cannot remove `{}`", path.display()), e))?;
        freed += size;
        if term.json {
            json_line(&[
                ("event", JsonValue::Str("removed")),
                ("kind", JsonValue::Str(kind)),
                ("path", JsonValue::Str(&path.display().to_string())),
                ("bytes", JsonValue::Int(size as i64)),
            ]);
        }
    }
    if term.json {
        json_line(&[
            ("event", JsonValue::Str("finished")),
            ("command", JsonValue::Str("clean")),
            ("bytes", JsonValue::Int(freed as i64)),
        ]);
    } else {
        finished(term, &format!("{} freed", format_size(freed)));
    }
    Ok(0)
}
