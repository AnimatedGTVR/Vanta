//! The Vanta package manager.
//!
//! A project is a directory with a `vanta.toml` manifest ([`manifest`]). Its
//! dependencies come from three kinds of source:
//!
//! * **path** — another project on disk, relative to the depending manifest;
//! * **git** — a repository fetched with the `git` command-line tool ([`git`]);
//! * **registry** — a named collection of packages ([`registry`]). The built-in
//!   registry `srclib` is the source library bundled with the toolchain; other
//!   registries are configured in the user's `config.toml` ([`config`]).
//!
//! [`resolve::resolve`] turns a manifest into a [`resolve::Resolution`]: one
//! version per package, in dependency order, every non-path package verified
//! against its SHA-256 checksum ([`sha256`]) and recorded in `vanta.lock`
//! ([`lock`]). The `vanta` subcommands that manage all of this live in
//! [`commands`].
//!
//! Vanta packages never run code at install time: there are no build scripts,
//! hooks or plugins. Fetching a package only copies source files.

pub mod commands;
pub mod config;
pub mod git;
pub mod lock;
pub mod manifest;
pub mod registry;
pub mod resolve;
pub mod semver;
pub mod sha256;
pub mod toml;

use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::term::{JsonValue, Term, json_line};

/// One problem in a manifest, config or lock file, pointing at its location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PkgDiagnostic {
    pub file: PathBuf,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub help: Option<String>,
}

impl PkgDiagnostic {
    pub fn new(file: &Path, pos: toml::Pos, message: impl Into<String>) -> PkgDiagnostic {
        PkgDiagnostic {
            file: file.to_path_buf(),
            line: pos.line,
            column: pos.column,
            message: message.into(),
            help: None,
        }
    }

    pub fn with_help(mut self, help: impl Into<String>) -> PkgDiagnostic {
        self.help = Some(help.into());
        self
    }

    /// Renders the diagnostic in the compiler's style, with the source line
    /// when the file can be read:
    ///
    /// ```text
    /// error: unknown key `verison` in [package]
    ///   --> vanta.toml:3:1
    ///    |
    ///  3 | verison = "0.1.0"
    ///    | ^^^^^^^
    ///    = help: did you mean `version`?
    /// ```
    pub fn render(&self, term: &Term) -> String {
        let source = fs::read_to_string(&self.file).ok();
        self.render_with_source(term, source.as_deref())
    }

    pub fn render_with_source(&self, term: &Term, source: Option<&str>) -> String {
        let mut out = format!(
            "{}: {}\n",
            term.paint(crate::term::Tone::Bad, true, "error"),
            term.bold(&self.message)
        );
        let number = self.line.to_string();
        let pad = " ".repeat(number.len());
        out.push_str(&format!(
            "{pad}{} {}:{}:{}\n",
            term.paint(crate::term::Tone::Accent, true, "-->"),
            display_path(&self.file),
            self.line,
            self.column
        ));
        let bar = term.paint(crate::term::Tone::Accent, true, "|");
        if let Some(text) = source.and_then(|s| s.lines().nth(self.line.saturating_sub(1))) {
            let text = text.trim_end();
            let column = self.column.max(1);
            let before: String = text.chars().take(column - 1).collect();
            let width = text
                .chars()
                .skip(column - 1)
                .take_while(|c| !c.is_whitespace() && !matches!(c, '=' | ',' | ']' | '}'))
                .count()
                .max(1);
            let indent: String = before
                .chars()
                .map(|c| if c == '\t' { '\t' } else { ' ' })
                .collect();
            out.push_str(&format!("{pad} {bar}\n"));
            out.push_str(&format!(
                "{} {bar} {text}\n",
                term.paint(crate::term::Tone::Accent, true, &number)
            ));
            out.push_str(&format!(
                "{pad} {bar} {indent}{}\n",
                term.paint(crate::term::Tone::Bad, true, &"^".repeat(width))
            ));
        }
        if let Some(help) = &self.help {
            out.push_str(&format!(
                "{pad} {} {}: {help}\n",
                term.paint(crate::term::Tone::Accent, true, "="),
                term.bold("help")
            ));
        }
        out
    }
}

/// Every failure the package manager reports.
#[derive(Debug)]
pub enum PkgError {
    /// Bad command-line usage (exit code 2).
    Usage {
        message: String,
        help: Option<String>,
    },
    /// Problems in a manifest, config or lock file, with locations.
    Diagnostics(Vec<PkgDiagnostic>),
    /// Any other failure (exit code 1).
    Failed {
        message: String,
        help: Option<String>,
    },
}

impl PkgError {
    pub fn msg(message: impl Into<String>) -> PkgError {
        PkgError::Failed {
            message: message.into(),
            help: None,
        }
    }

    pub fn usage(message: impl Into<String>) -> PkgError {
        PkgError::Usage {
            message: message.into(),
            help: None,
        }
    }

    pub fn io(context: impl fmt::Display, error: io::Error) -> PkgError {
        PkgError::msg(format!("{context}: {error}"))
    }

    pub fn with_help(self, text: impl Into<String>) -> PkgError {
        match self {
            PkgError::Usage { message, .. } => PkgError::Usage {
                message,
                help: Some(text.into()),
            },
            PkgError::Failed { message, .. } => PkgError::Failed {
                message,
                help: Some(text.into()),
            },
            other => other,
        }
    }

    /// The process exit code for this error.
    pub fn exit_code(&self) -> i32 {
        match self {
            PkgError::Usage { .. } => 2,
            _ => 1,
        }
    }

    /// Prints the error through `term` (stderr, or a JSON line with `--json`).
    pub fn report(&self, term: &Term) {
        match self {
            PkgError::Diagnostics(diagnostics) => {
                for d in diagnostics {
                    if term.json {
                        let help = d.help.as_deref().map(crate::term::json_escape);
                        let file = display_path(&d.file);
                        json_line(&[
                            ("event", JsonValue::Str("diagnostic")),
                            ("severity", JsonValue::Str("error")),
                            ("file", JsonValue::Str(&file)),
                            ("line", JsonValue::Int(d.line as i64)),
                            ("column", JsonValue::Int(d.column as i64)),
                            ("message", JsonValue::Str(&d.message)),
                            ("help", JsonValue::Raw(help.as_deref().unwrap_or("null"))),
                        ]);
                    } else {
                        eprint!("{}", d.render(term));
                    }
                }
                if !term.json && diagnostics.len() > 1 {
                    term.error(&format!("{} problems found", diagnostics.len()));
                }
            }
            PkgError::Usage { message, help } | PkgError::Failed { message, help } => {
                term.error(message);
                if let Some(help) = help
                    && !term.json
                {
                    eprintln!(
                        "  {} {}: {help}",
                        term.paint(crate::term::Tone::Accent, true, "="),
                        term.bold("help")
                    );
                }
            }
        }
    }
}

impl fmt::Display for PkgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PkgError::Diagnostics(diagnostics) => {
                for (i, d) in diagnostics.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(
                        f,
                        "{}:{}:{}: {}",
                        display_path(&d.file),
                        d.line,
                        d.column,
                        d.message
                    )?;
                    if let Some(help) = &d.help {
                        write!(f, " (help: {help})")?;
                    }
                }
                Ok(())
            }
            PkgError::Usage { message, help } | PkgError::Failed { message, help } => {
                write!(f, "{message}")?;
                if let Some(help) = help {
                    write!(f, " (help: {help})")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for PkgError {}

/// Shows `path` relative to the current directory when it is inside it.
pub fn display_path(path: &Path) -> String {
    if let Ok(cwd) = std::env::current_dir()
        && let Ok(rel) = path.strip_prefix(&cwd)
        && !rel.as_os_str().is_empty()
    {
        return rel.display().to_string();
    }
    path.display().to_string()
}

/// Names that cannot be packages: the standard library prefix, the toolchain
/// itself, and file names Windows reserves.
const RESERVED_NAMES: &[&str] = &[
    "std", "vanta", "srclib", "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "lpt1",
    "lpt2", "lpt3",
];

/// Checks a package name: `[a-z][a-z0-9_-]*`, at most 64 bytes, not reserved.
pub fn validate_name(name: &str) -> Result<(), String> {
    validate_identifier(name)?;
    if RESERVED_NAMES.contains(&name) {
        return Err(format!("`{name}` is a reserved name"));
    }
    Ok(())
}

/// The character rules shared by package, registry and profile names.
pub fn validate_identifier(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("package names cannot be empty".into());
    }
    if name.len() > 64 {
        return Err(format!(
            "`{name}` is {} characters long; names are limited to 64",
            name.len()
        ));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or('a');
    if !first.is_ascii_lowercase() {
        return Err(format!(
            "`{name}` must start with a lowercase ASCII letter (a-z)"
        ));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-'))
    {
        return Err(format!(
            "`{name}` contains `{bad}`; names may only use a-z, 0-9, `_` and `-`"
        ));
    }
    Ok(())
}

/// The module prefix the compiler uses for a package: `-` becomes `_`.
pub fn module_name(package: &str) -> String {
    package.replace('-', "_")
}

/// Edit distance counting insertions, deletions, substitutions and swaps of
/// adjacent characters (optimal string alignment), so `biuld` is one edit
/// from `build`.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

/// The closest candidate to `word`, if it is close enough to be a likely typo.
pub fn did_you_mean<'a>(word: &str, candidates: &[&'a str]) -> Option<&'a str> {
    let limit = (word.chars().count() / 3).max(1);
    candidates
        .iter()
        .map(|c| (edit_distance(word, c), *c))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

/// Removes credentials from a URL before it is printed or stored:
/// `https://user:token@host/x` becomes `https://***@host/x`. The user name of
/// an `ssh://user@host` or `git@host:path` address is kept (it is not a secret),
/// but a password is not.
pub fn redact_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_string();
    };
    let rest = &url[scheme_end + 3..];
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return url.to_string();
    };
    let userinfo = &authority[..at];
    let scheme = &url[..scheme_end];
    let replacement = if scheme == "ssh" {
        match userinfo.split_once(':') {
            Some((user, _)) => format!("{user}:***"),
            None => userinfo.to_string(),
        }
    } else {
        "***".to_string()
    };
    format!("{}://{}@{}", scheme, replacement, &rest[at + 1..])
}

/// A path relative to `base` (both should be absolute and normalized), using
/// `..` where needed. Falls back to `to` itself when there is no common root.
pub fn relative_path(base: &Path, to: &Path) -> PathBuf {
    let base: Vec<Component> = base.components().collect();
    let target: Vec<Component> = to.components().collect();
    if base.first() != target.first() {
        return to.to_path_buf();
    }
    let common = base
        .iter()
        .zip(target.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = PathBuf::new();
    for _ in common..base.len() {
        out.push("..");
    }
    for c in &target[common..] {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// `/`-separated form of a relative path, used in lockfiles and checksums.
pub fn slash_path(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

/// Canonicalizes a path, stripping the `\\?\` prefix Windows adds so paths
/// stay readable and comparable.
pub fn canonical(path: &Path) -> io::Result<PathBuf> {
    let p = fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\")
            && !stripped.starts_with("UNC")
        {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(p)
}

/// Pluralizes a count: `1 package`, `3 packages`, `2 dependencies`.
pub fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("{count} {word}")
    } else if let Some(stem) = word.strip_suffix('y') {
        format!("{count} {stem}ies")
    } else {
        format!("{count} {word}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(validate_name("vector").is_ok());
        assert!(validate_name("my-lib_2").is_ok());
        assert!(validate_name("Vector").is_err());
        assert!(validate_name("2d").is_err());
        assert!(validate_name("a.b").is_err());
        assert!(validate_name("std").is_err());
        assert!(validate_name(&"a".repeat(65)).is_err());
        assert!(validate_name(&"a".repeat(64)).is_ok());
    }

    #[test]
    fn suggestions() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("biuld", "build"), 1);
        assert_eq!(
            did_you_mean("verison", &["name", "version", "license"]),
            Some("version")
        );
        assert_eq!(did_you_mean("zzzzzz", &["name", "version"]), None);
    }

    #[test]
    fn redaction() {
        assert_eq!(
            redact_url("https://user:secret@github.com/x/y"),
            "https://***@github.com/x/y"
        );
        assert_eq!(
            redact_url("https://token@github.com/x/y"),
            "https://***@github.com/x/y"
        );
        assert_eq!(redact_url("ssh://git:pw@host/x"), "ssh://git:***@host/x");
        assert_eq!(redact_url("ssh://git@host/x"), "ssh://git@host/x");
        assert_eq!(redact_url("git@github.com:x/y"), "git@github.com:x/y");
        assert_eq!(
            redact_url("https://github.com/a@b"),
            "https://github.com/a@b"
        );
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path(Path::new("/a/b/c"), Path::new("/a/d")),
            PathBuf::from("../../d")
        );
        assert_eq!(
            relative_path(Path::new("/a"), Path::new("/a/b")),
            PathBuf::from("b")
        );
        assert_eq!(
            relative_path(Path::new("/a"), Path::new("/a")),
            PathBuf::from(".")
        );
    }
}
