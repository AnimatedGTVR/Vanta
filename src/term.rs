//! Terminal output shared by every `vanta` command.
//!
//! One visual language: a short badge header, right-aligned status verbs in a
//! 12-column gutter, dim secondary details, and plain or JSON fallbacks. Status
//! output goes to stderr so stdout stays free for program output and data.

use std::env;
use std::io::{self, IsTerminal, Write};

pub const GUTTER: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verbosity {
    Quiet,
    Normal,
    Verbose,
}

/// Output controls parsed from global command-line flags.
#[derive(Clone, Debug)]
pub struct OutputOptions {
    pub color: ColorChoice,
    pub verbosity: Verbosity,
    pub json: bool,
    pub plain: bool,
}

impl Default for OutputOptions {
    fn default() -> Self {
        OutputOptions {
            color: ColorChoice::Auto,
            verbosity: Verbosity::Normal,
            json: false,
            plain: false,
        }
    }
}

impl OutputOptions {
    /// Removes the global output flags from `args`, returning an error for a bad value.
    pub fn extract(args: &mut Vec<String>) -> Result<OutputOptions, String> {
        let mut options = OutputOptions::default();
        let mut kept = Vec::with_capacity(args.len());
        let mut passthrough = false;
        for arg in args.drain(..) {
            if passthrough {
                kept.push(arg);
                continue;
            }
            match arg.as_str() {
                "--" => {
                    passthrough = true;
                    kept.push(arg);
                }
                "-q" | "--quiet" => options.verbosity = Verbosity::Quiet,
                "-v" | "--verbose" => options.verbosity = Verbosity::Verbose,
                "--json" => options.json = true,
                "--plain" => options.plain = true,
                "--color" => options.color = ColorChoice::Always,
                _ if arg.starts_with("--color=") => {
                    options.color = match &arg["--color=".len()..] {
                        "auto" => ColorChoice::Auto,
                        "always" => ColorChoice::Always,
                        "never" => ColorChoice::Never,
                        other => {
                            return Err(format!(
                                "invalid value `{other}` for `--color` (expected auto, always or never)"
                            ));
                        }
                    }
                }
                _ => kept.push(arg),
            }
        }
        *args = kept;
        Ok(options)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Progress verbs: Compiling, Resolving.
    Accent,
    /// Completion: Finished, PASS.
    Good,
    Warn,
    Bad,
    Dim,
}

/// The configured terminal. Cheap to copy around by reference.
#[derive(Clone, Debug)]
pub struct Term {
    pub color: bool,
    pub unicode: bool,
    pub verbosity: Verbosity,
    pub json: bool,
    pub plain: bool,
    /// stderr is an interactive terminal and not CI: animations may be used.
    pub interactive: bool,
    pub width: usize,
}

impl Term {
    pub fn new(options: &OutputOptions) -> Term {
        let stderr_tty = io::stderr().is_terminal();
        let ci = env::var_os("CI").is_some();
        let no_color = env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let dumb = env::var("TERM").is_ok_and(|t| t == "dumb");
        let color = match options.color {
            ColorChoice::Always => true,
            ColorChoice::Never => false,
            ColorChoice::Auto => {
                stderr_tty && !no_color && !dumb && !options.plain && !options.json
            }
        };
        let unicode = !options.plain && unicode_capable();
        let width = env::var("COLUMNS")
            .ok()
            .and_then(|c| c.parse().ok())
            .unwrap_or(80usize)
            .clamp(40, 200);
        Term {
            color,
            unicode,
            verbosity: options.verbosity,
            json: options.json,
            plain: options.plain,
            interactive: stderr_tty && !ci && !options.plain && !options.json,
            width,
        }
    }

    /// A terminal that never colors: used by tests and the library API.
    pub fn plain() -> Term {
        Term {
            color: false,
            unicode: false,
            verbosity: Verbosity::Normal,
            json: false,
            plain: true,
            interactive: false,
            width: 80,
        }
    }

    pub fn quiet(&self) -> bool {
        self.verbosity == Verbosity::Quiet
    }

    pub fn verbose(&self) -> bool {
        self.verbosity == Verbosity::Verbose
    }

    /// Wraps `text` in the escape codes for `tone` when color is enabled.
    pub fn paint(&self, tone: Tone, bold: bool, text: &str) -> String {
        if !self.color {
            return text.to_string();
        }
        let code = match tone {
            Tone::Accent => "36",
            Tone::Good => "32",
            Tone::Warn => "33",
            Tone::Bad => "31",
            Tone::Dim => "2",
        };
        if bold {
            format!("\x1b[1;{code}m{text}\x1b[0m")
        } else {
            format!("\x1b[{code}m{text}\x1b[0m")
        }
    }

    pub fn bold(&self, text: &str) -> String {
        if self.color {
            format!("\x1b[1m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn dim(&self, text: &str) -> String {
        self.paint(Tone::Dim, false, text)
    }

    /// ` VANTA  v0.1.0` — the one header line a command prints before its work.
    pub fn header(&self, subtitle: &str) {
        if self.quiet() || self.json {
            return;
        }
        let badge = if self.color {
            "\x1b[1;7;36m VANTA \x1b[0m".to_string()
        } else if self.plain {
            "VANTA".to_string()
        } else {
            " VANTA ".to_string()
        };
        eprintln!("{badge}  {}", self.bold(subtitle));
        eprintln!();
    }

    /// `   Compiling  application`
    pub fn status(&self, tone: Tone, verb: &str, message: &str) {
        if self.quiet() || self.json {
            return;
        }
        eprintln!("{}", self.status_line(tone, verb, message));
    }

    pub fn status_line(&self, tone: Tone, verb: &str, message: &str) -> String {
        let padded = format!("{verb:>GUTTER$}");
        format!("{}  {message}", self.paint(tone, true, &padded))
    }

    /// A status line shown only with `--verbose`.
    pub fn verbose_status(&self, verb: &str, message: &str) {
        if self.verbose() {
            self.status(Tone::Dim, verb, message);
        }
    }

    /// A continuation line aligned under the status messages.
    pub fn detail(&self, message: &str) {
        if self.quiet() || self.json {
            return;
        }
        eprintln!("{:GUTTER$}  {}", "", self.dim(message));
    }

    pub fn blank(&self) {
        if !self.quiet() && !self.json {
            eprintln!();
        }
    }

    pub fn warning(&self, message: &str) {
        if self.json {
            return;
        }
        eprintln!("{}: {message}", self.paint(Tone::Warn, true, "warning"));
    }

    /// Errors are printed even with `--quiet`.
    pub fn error(&self, message: &str) {
        if self.json {
            json_line(&[("event", JsonValue::Str("error")), ("message", JsonValue::Str(message))]);
            return;
        }
        eprintln!("{}: {message}", self.paint(Tone::Bad, true, "error"));
    }

    /// `  PASS  memory::allocation` — a fixed-width tag column used by test output.
    pub fn tag_line(&self, tone: Tone, tag: &str, message: &str) {
        if self.json {
            return;
        }
        let tag = format!("{tag:^6}");
        let painted = if self.color {
            let code = match tone {
                Tone::Good => "1;30;42",
                Tone::Bad => "1;37;41",
                Tone::Warn => "1;30;43",
                Tone::Accent => "1;30;46",
                Tone::Dim => "2",
            };
            format!("\x1b[{code}m{tag}\x1b[0m")
        } else {
            tag
        };
        eprintln!("  {painted}  {message}");
    }

    /// `  Result  4 passed, 0 failed`
    pub fn summary(&self, key: &str, value: &str) {
        if self.json {
            return;
        }
        eprintln!("  {}  {value}", self.bold(&format!("{key:<6}")));
    }

    /// The symbol used for a list bullet.
    pub fn bullet(&self) -> &'static str {
        if self.unicode { "•" } else { "*" }
    }
}

fn unicode_capable() -> bool {
    if cfg!(windows) {
        // Windows Terminal, VS Code and modern conhost all render UTF-8.
        return env::var_os("WT_SESSION").is_some()
            || env::var("TERM_PROGRAM").is_ok_and(|p| p == "vscode")
            || env::var_os("VANTA_UNICODE").is_some();
    }
    let locale = env::var("LC_ALL")
        .or_else(|_| env::var("LC_CTYPE"))
        .or_else(|_| env::var("LANG"))
        .unwrap_or_default()
        .to_ascii_uppercase();
    locale.contains("UTF-8") || locale.contains("UTF8")
}

/// Human-readable byte size: `124 KiB`.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `0.84s`, `12ms`.
pub fn format_duration(duration: std::time::Duration) -> String {
    let secs = duration.as_secs_f64();
    if secs >= 1.0 {
        format!("{secs:.2}s")
    } else if secs >= 0.01 {
        format!("{secs:.2}s")
    } else {
        format!("{:.1}ms", secs * 1000.0)
    }
}

/// A minimal JSON value for stable, machine-readable output lines.
pub enum JsonValue<'a> {
    Str(&'a str),
    Num(f64),
    Int(i64),
    Bool(bool),
    Raw(&'a str),
}

pub fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn json_object(fields: &[(&str, JsonValue)]) -> String {
    let mut out = String::from("{");
    for (i, (key, value)) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_escape(key));
        out.push(':');
        match value {
            JsonValue::Str(s) => out.push_str(&json_escape(s)),
            JsonValue::Num(n) => out.push_str(&format!("{n}")),
            JsonValue::Int(n) => out.push_str(&n.to_string()),
            JsonValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            JsonValue::Raw(raw) => out.push_str(raw),
        }
    }
    out.push('}');
    out
}

/// Writes one JSON object as a line on stdout.
pub fn json_line(fields: &[(&str, JsonValue)]) {
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{}", json_object(fields));
}
