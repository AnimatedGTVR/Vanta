//! Diagnostics with stable codes and source snippets.
//!
//! Codes are grouped by phase: V01xx syntax, V02xx types, V03xx ownership and
//! claims, V04xx contracts and compile-time evaluation, V05xx names and modules,
//! V06xx regions and tactics, V07xx concurrency, V08xx unsafe code and FFI,
//! V09xx backend and toolchain.

use crate::syntax::token::Span;
use crate::term::{JsonValue, Term, Tone, json_escape, json_object};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FileId(pub u32);

pub struct SourceFile {
    pub path: PathBuf,
    /// Path shown in diagnostics (relative to the project when possible).
    pub display: String,
    pub text: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    pub fn new(path: PathBuf, display: String, text: String) -> SourceFile {
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i as u32 + 1);
            }
        }
        SourceFile {
            path,
            display,
            text,
            line_starts,
        }
    }

    /// 1-based line and column (in characters) of a byte offset.
    pub fn line_col(&self, offset: u32) -> (usize, usize) {
        let line = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.line_starts[line] as usize;
        let end = (offset as usize).min(self.text.len());
        let col = self.text.get(start..end).map_or(end - start, |s| s.chars().count());
        (line + 1, col + 1)
    }

    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_starts[line - 1] as usize;
        let end = self
            .line_starts
            .get(line)
            .map_or(self.text.len(), |e| *e as usize);
        self.text[start..end].trim_end_matches(['\n', '\r'])
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }
}

#[derive(Default)]
pub struct SourceMap {
    pub files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn add(&mut self, file: SourceFile) -> FileId {
        self.files.push(file);
        FileId(self.files.len() as u32 - 1)
    }

    pub fn get(&self, id: FileId) -> &SourceFile {
        &self.files[id.0 as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug)]
pub struct Label {
    pub file: FileId,
    pub span: Span,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub primary: Option<Label>,
    pub secondary: Vec<Label>,
    pub notes: Vec<String>,
    pub help: Vec<String>,
}

/// Builder methods for a diagnostic already stored in a list (returned by
/// helpers such as `Checker::err`).
pub trait DiagExt {
    fn also(self, file: FileId, span: Span, text: impl Into<String>) -> Self;
    fn note(self, text: impl Into<String>) -> Self;
    fn help(self, text: impl Into<String>) -> Self;
}

impl DiagExt for &mut Diagnostic {
    fn also(self, file: FileId, span: Span, text: impl Into<String>) -> Self {
        self.secondary.push(Label { file, span, text: text.into() });
        self
    }

    fn note(self, text: impl Into<String>) -> Self {
        self.notes.push(text.into());
        self
    }

    fn help(self, text: impl Into<String>) -> Self {
        self.help.push(text.into());
        self
    }
}

impl Diagnostic {
    pub fn error(code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            code,
            message: message.into(),
            primary: None,
            secondary: Vec::new(),
            notes: Vec::new(),
            help: Vec::new(),
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(code, message)
        }
    }

    pub fn at(mut self, file: FileId, span: Span, text: impl Into<String>) -> Diagnostic {
        self.primary = Some(Label {
            file,
            span,
            text: text.into(),
        });
        self
    }

    pub fn also(mut self, file: FileId, span: Span, text: impl Into<String>) -> Diagnostic {
        self.secondary.push(Label {
            file,
            span,
            text: text.into(),
        });
        self
    }

    pub fn note(mut self, text: impl Into<String>) -> Diagnostic {
        self.notes.push(text.into());
        self
    }

    pub fn help(mut self, text: impl Into<String>) -> Diagnostic {
        self.help.push(text.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// `file:line:col` of the primary label, if any.
    pub fn location(&self, sources: &SourceMap) -> Option<(String, usize, usize)> {
        let label = self.primary.as_ref()?;
        let file = sources.get(label.file);
        let (line, col) = file.line_col(label.span.start);
        Some((file.display.clone(), line, col))
    }

    /// Renders in the rustc-like style:
    ///
    /// ```text
    /// error[V0204]: incompatible types
    ///
    ///   --> src/main.va:12:18
    ///    |
    /// 12 |     count: i32 = "hello"
    ///    |                  ^^^^^^^ expected i32, found str
    ///    |
    ///    = help: use an integer value or change the declared type
    /// ```
    pub fn render(&self, sources: &SourceMap, term: &Term) -> String {
        let (word, tone) = match self.severity {
            Severity::Error => ("error", Tone::Bad),
            Severity::Warning => ("warning", Tone::Warn),
            Severity::Note => ("note", Tone::Accent),
        };
        let mut out = String::new();
        out.push_str(&term.paint(tone, true, &format!("{word}[{}]", self.code)));
        out.push_str(&term.bold(&format!(": {}", self.message)));
        out.push('\n');
        let mut labels: Vec<(&Label, bool)> = Vec::new();
        if let Some(primary) = &self.primary {
            labels.push((primary, true));
        }
        for label in &self.secondary {
            labels.push((label, false));
        }
        let gutter = labels
            .iter()
            .map(|(l, _)| {
                let f = sources.get(l.file);
                f.line_col(l.span.end.max(l.span.start)).0.to_string().len()
            })
            .max()
            .unwrap_or(1);
        let pad = " ".repeat(gutter);
        let bar = term.paint(Tone::Accent, true, "|");
        // Labels are grouped by file (the primary label's file first) and shown
        // in source order, like rustc.
        let mut files: Vec<FileId> = Vec::new();
        for (l, _) in &labels {
            if !files.contains(&l.file) {
                files.push(l.file);
            }
        }
        for fid in files {
            let file = sources.get(fid);
            let mut group: Vec<&(&Label, bool)> = labels.iter().filter(|(l, _)| l.file == fid).collect();
            let anchor = group.iter().find(|(_, p)| *p).unwrap_or(&group[0]).0;
            let (aline, acol) = file.line_col(anchor.span.start);
            out.push_str(&format!("{pad}{} {}:{aline}:{acol}\n", term.paint(Tone::Accent, true, "-->"), file.display));
            out.push_str(&format!("{pad} {bar}\n"));
            group.sort_by_key(|(l, p)| (l.span.start, !*p));
            let mut last_line: Option<usize> = None;
            for (label, primary) in group {
                let (line, col) = file.line_col(label.span.start);
                let text = file.line_text(line);
                if last_line != Some(line) {
                    if let Some(prev) = last_line {
                        if line > prev + 1 {
                            out.push_str(&format!("{}\n", term.paint(Tone::Accent, true, "...")));
                        }
                    }
                    out.push_str(&format!("{} {bar} {}\n", term.paint(Tone::Accent, true, &format!("{line:>gutter$}")), text.replace('\t', "    ")));
                    last_line = Some(line);
                }
                let (end_line, end_col) = file.line_col(label.span.end);
                let width = if end_line == line && end_col > col {
                    end_col - col
                } else if end_line == line {
                    1
                } else {
                    text.chars().count().saturating_sub(col - 1).max(1)
                };
                let prefix: String = text.chars().take(col - 1).map(|c| if c == '\t' { "    " } else { " " }).collect();
                let marker = if *primary { "^" } else { "-" };
                let carets = term.paint(
                    if *primary { tone } else { Tone::Accent },
                    true,
                    &format!("{}{}", marker.repeat(width), if label.text.is_empty() { String::new() } else { format!(" {}", label.text) }),
                );
                out.push_str(&format!("{pad} {bar} {prefix}{carets}\n"));
            }
        }
        if !labels.is_empty() && (!self.notes.is_empty() || !self.help.is_empty()) {
            out.push_str(&format!("{pad} {bar}\n"));
        }
        for note in &self.notes {
            out.push_str(&format!("{pad} = {}: {note}\n", term.bold("note")));
        }
        for help in &self.help {
            out.push_str(&format!("{pad} = {}: {help}\n", term.bold("help")));
        }
        out.push('\n');
        out
    }

    /// One stable JSON object (no decoration) for `--json` output.
    pub fn to_json(&self, sources: &SourceMap) -> String {
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        let mut fields = vec![
            ("event", JsonValue::Str("diagnostic")),
            ("severity", JsonValue::Str(severity)),
            ("code", JsonValue::Str(self.code)),
            ("message", JsonValue::Str(&self.message)),
        ];
        let location;
        let (file, line, col, end_line, end_col);
        if let Some(label) = &self.primary {
            let f = sources.get(label.file);
            let (l, c) = f.line_col(label.span.start);
            let (el, ec) = f.line_col(label.span.end);
            file = f.display.clone();
            line = l as i64;
            col = c as i64;
            end_line = el as i64;
            end_col = ec as i64;
            fields.push(("file", JsonValue::Str(&file)));
            fields.push(("line", JsonValue::Int(line)));
            fields.push(("column", JsonValue::Int(col)));
            fields.push(("end_line", JsonValue::Int(end_line)));
            fields.push(("end_column", JsonValue::Int(end_col)));
            fields.push(("label", JsonValue::Str(&label.text)));
        }
        let help = format!(
            "[{}]",
            self.help.iter().map(|h| json_escape(h)).collect::<Vec<_>>().join(",")
        );
        let notes = format!(
            "[{}]",
            self.notes.iter().map(|h| json_escape(h)).collect::<Vec<_>>().join(",")
        );
        fields.push(("help", JsonValue::Raw(&help)));
        fields.push(("notes", JsonValue::Raw(&notes)));
        location = json_object(&fields);
        location
    }
}

/// Accumulates diagnostics across phases.
#[derive(Default)]
pub struct Diagnostics {
    pub list: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn push(&mut self, d: Diagnostic) {
        self.list.push(d);
    }

    pub fn error_count(&self) -> usize {
        self.list.iter().filter(|d| d.is_error()).count()
    }

    pub fn warning_count(&self) -> usize {
        self.list
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    pub fn has_errors(&self) -> bool {
        self.list.iter().any(|d| d.is_error())
    }

    pub fn extend(&mut self, other: impl IntoIterator<Item = Diagnostic>) {
        self.list.extend(other);
    }
}

/// Levenshtein distance for did-you-mean suggestions.
pub fn edit_distance(a: &str, b: &str) -> usize {
    // Optimal string alignment: insertions, deletions, substitutions and
    // transpositions of adjacent characters each cost 1 (`buidl` -> `build`).
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let w = b.len() + 1;
    let mut d = vec![0usize; (a.len() + 1) * w];
    for i in 0..=a.len() {
        d[i * w] = i;
    }
    for (j, cell) in d.iter_mut().enumerate().take(w) {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[(i - 1) * w + j] + 1).min(d[i * w + j - 1] + 1).min(d[(i - 1) * w + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[(i - 2) * w + j - 2] + 1);
            }
            d[i * w + j] = v;
        }
    }
    d[a.len() * w + b.len()]
}

/// The closest candidate within a small edit distance.
pub fn suggest<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (name.len() / 3).clamp(1, 3);
    candidates
        .into_iter()
        .filter(|c| *c != name)
        .map(|c| (edit_distance(name, c), c))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}
