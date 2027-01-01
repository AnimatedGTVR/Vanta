//! Hover, completion and cross-file go to definition for `vanta lsp`.
//!
//! Everything here works from source text: the open file, the files of the
//! modules it imports with `use` (the standard library or the project), and a
//! table of keywords. It does not run the type checker, so it answers
//! instantly and keeps working while the file has errors. The type of a
//! variable is guessed from its declaration (`x = Name(...)`, `x: Name`),
//! which covers the common cases for `x.` completion.

use std::path::{Path, PathBuf};

use super::{Json, n, obj, offset_of, path_to_uri, range, s, uri_to_path};
use crate::diag::FileId;
use crate::syntax::ast::{self, ItemKind, MemberKind, Vis};
use crate::syntax::{lexer, parser};

/// LSP `CompletionItemKind` values used here.
mod kind {
    pub const METHOD: usize = 2;
    pub const FUNCTION: usize = 3;
    pub const FIELD: usize = 5;
    pub const VARIABLE: usize = 6;
    pub const CLASS: usize = 7;
    pub const INTERFACE: usize = 8;
    pub const MODULE: usize = 9;
    pub const PROPERTY: usize = 10;
    pub const ENUM: usize = 13;
    pub const KEYWORD: usize = 14;
    pub const ENUM_MEMBER: usize = 20;
    pub const CONSTANT: usize = 21;
    pub const STRUCT: usize = 22;
}

/// Something with a name that can be shown in a hover or a completion list.
#[derive(Clone, Debug)]
struct Decl {
    name: String,
    kind: usize,
    /// The first line of the declaration, without the opening `[`.
    signature: String,
    doc: Option<String>,
    /// Where it is declared (for go to definition).
    uri: String,
    start: u32,
    end: u32,
    public: bool,
}

/// A parsed source file.
struct Source {
    uri: String,
    text: String,
    file: ast::File,
}

fn parse(uri: &str, text: &str) -> Option<Source> {
    let lexed = lexer::lex(text, FileId(0)).ok()?;
    let (file, _) = parser::parse(text, &lexed, FileId(0));
    Some(Source { uri: uri.to_string(), text: text.to_string(), file })
}

fn load(path: &Path) -> Option<Source> {
    let text = std::fs::read_to_string(path).ok()?;
    parse(&path_to_uri(path), &text)
}

/// The first line of a declaration, as written, without a trailing `[`.
fn signature(text: &str, start: u32) -> String {
    let rest = &text[start as usize..];
    let line = rest.lines().next().unwrap_or("").trim();
    let line = line.strip_suffix('[').unwrap_or(line).trim_end();
    line.to_string()
}

impl Source {
    fn decl(&self, name: &ast::Ident, kind: usize, start: u32, doc: &Option<String>, vis: Vis) -> Decl {
        Decl {
            name: name.name.clone(),
            kind,
            signature: signature(&self.text, start),
            doc: doc.clone(),
            uri: self.uri.clone(),
            start: name.span.start,
            end: name.span.end,
            public: vis == Vis::Public,
        }
    }

    /// The top-level declarations of the file.
    fn items(&self) -> Vec<Decl> {
        let mut out = Vec::new();
        for item in &self.file.items {
            let (name, k) = match &item.kind {
                ItemKind::Func(f) => (&f.name, kind::FUNCTION),
                ItemKind::Type(t) => (&t.name, kind::STRUCT),
                ItemKind::Enum(e) => (&e.name, kind::ENUM),
                ItemKind::Interface(i) => (&i.name, kind::INTERFACE),
                ItemKind::Alias { name, .. } => (name, kind::CLASS),
                ItemKind::Const { name, .. } => (name, kind::CONSTANT),
                ItemKind::Var { name, .. } => (name, kind::VARIABLE),
                _ => continue,
            };
            out.push(self.decl(name, k, item.span.start, &item.doc, item.vis));
        }
        out
    }

    /// Fields, methods, properties and variants of a type declared in this file.
    fn members(&self, type_name: &str) -> Vec<Decl> {
        let mut out = Vec::new();
        for item in &self.file.items {
            let (members, variants): (&[ast::Member], &[ast::Variant]) = match &item.kind {
                ItemKind::Type(t) if t.name.name == type_name => (&t.members, &[]),
                ItemKind::Enum(e) if e.name.name == type_name => (&e.members, &e.variants),
                _ => continue,
            };
            for v in variants {
                out.push(self.decl(&v.name, kind::ENUM_MEMBER, v.span.start, &None, item.vis));
            }
            for m in members {
                let (name, k) = match &m.kind {
                    MemberKind::Field { name, .. } => (name, kind::FIELD),
                    MemberKind::Method(f) => (&f.name, kind::METHOD),
                    MemberKind::Property { name, .. } => (name, kind::PROPERTY),
                    MemberKind::Init(_) | MemberKind::Deinit(_) => continue,
                };
                // Members are public when the member says so, or (fields) when the type is.
                let vis = if m.vis == Vis::Default { item.vis } else { m.vis };
                out.push(self.decl(name, k, m.span.start, &m.doc, vis));
            }
        }
        out
    }

    /// `use` lines: (the name it is reachable as, module path, imported names).
    fn imports(&self) -> Vec<(String, Vec<String>, Vec<String>)> {
        self.file
            .uses
            .iter()
            .map(|u| {
                let path: Vec<String> = u.path.iter().map(|i| i.name.clone()).collect();
                let alias = u.alias.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| path.last().cloned().unwrap_or_default());
                (alias, path, u.names.iter().map(|i| i.name.clone()).collect())
            })
            .collect()
    }
}

/// The file of a module: `std.a.b` is `stdlib/a/b.va`; other modules are
/// looked up under the project's `src/`, then next to the current file.
fn module_file(module: &[String], current: &Path) -> Option<PathBuf> {
    let (first, rest) = module.split_first()?;
    if first == "std" {
        let mut p = crate::paths::stdlib_dir();
        for part in rest {
            p.push(part);
        }
        p.set_extension("va");
        return p.is_file().then_some(p);
    }
    let mut roots = Vec::new();
    if let Some(manifest) = crate::pkg::manifest::find_manifest_path(current.parent().unwrap_or(Path::new("."))) {
        if let Some(dir) = manifest.parent() {
            roots.push(dir.join("src"));
        }
    }
    if let Some(dir) = current.parent() {
        roots.push(dir.to_path_buf());
    }
    for root in roots {
        let mut p = root;
        for part in module {
            p.push(part);
        }
        p.set_extension("va");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Names of the standard library modules, for `use std.` completion.
fn std_modules() -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            if p.is_dir() {
                walk(&p, &format!("{prefix}{name}."), out);
            } else if p.extension().is_some_and(|x| x == "va") {
                out.push(format!("{prefix}{name}"));
            }
        }
    }
    let mut out = Vec::new();
    walk(&crate::paths::stdlib_dir(), "", &mut out);
    out.sort();
    out
}

// ----- the word under the cursor ---------------------------------------------

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The identifier around `off`, and the identifier before a `.` in front of it
/// (`io` for `io.print`).
fn word_at(text: &str, off: usize) -> Option<(String, Option<String>)> {
    let b = text.as_bytes();
    let off = off.min(b.len());
    let mut a = off;
    while a > 0 && is_ident(b[a - 1]) {
        a -= 1;
    }
    let mut e = off;
    while e < b.len() && is_ident(b[e]) {
        e += 1;
    }
    if a == e {
        return None;
    }
    Some((text[a..e].to_string(), qualifier_before(text, a)))
}

fn qualifier_before(text: &str, a: usize) -> Option<String> {
    let b = text.as_bytes();
    if a == 0 || b[a - 1] != b'.' {
        return None;
    }
    let end = a - 1;
    let mut start = end;
    while start > 0 && is_ident(b[start - 1]) {
        start -= 1;
    }
    (start < end).then(|| text[start..end].to_string())
}

/// Guesses the type name of a variable from its declaration in the text:
/// `x = Name(...)`, `x = Name[T](...)`, `x = Name.f(...)`, `x: Name`.
fn guess_type(text: &str, var: &str) -> Option<String> {
    for line in text.lines() {
        let l = line.trim_start();
        let l = l.strip_prefix("mut ").unwrap_or(l);
        let Some(rest) = l.strip_prefix(var) else { continue };
        let rest = rest.trim_start();
        let ty = if let Some(r) = rest.strip_prefix(':') {
            r.trim_start()
        } else if let Some(r) = rest.strip_prefix('=') {
            if r.starts_with('=') {
                continue;
            }
            r.trim_start()
        } else {
            continue;
        };
        let name: String = ty.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if name.starts_with(|c: char| c.is_ascii_uppercase()) {
            return Some(name);
        }
    }
    None
}

// ----- the analysis ------------------------------------------------------------

/// What the server knows about one open file.
pub(super) struct Context {
    current: Source,
    path: Option<PathBuf>,
}

impl Context {
    pub(super) fn new(uri: &str, text: &str) -> Option<Context> {
        Some(Context { current: parse(uri, text)?, path: uri_to_path(uri) })
    }

    fn module(&self, path: &[String]) -> Option<Source> {
        load(&module_file(path, self.path.as_deref()?)?)
    }

    /// The module a name refers to when used before a `.` (`io` in `io.print`).
    fn module_named(&self, alias: &str) -> Option<Source> {
        let (_, path, _) = self.current.imports().into_iter().find(|(a, _, names)| a == alias && names.is_empty())?;
        self.module(&path)
    }

    /// A type declared in this file, or imported by name (`use std.collections [List]`).
    fn type_source(&self, name: &str) -> Option<Source> {
        if self.current.items().iter().any(|d| d.name == name) {
            return parse(&self.current.uri, &self.current.text);
        }
        for (_, path, names) in self.current.imports() {
            if names.iter().any(|n| n == name) {
                return self.module(&path);
            }
        }
        // The prelude (`std.core`) is always imported: `String`, ...
        self.module(&["std".into(), "core".into()]).filter(|m| m.items().iter().any(|d| d.name == name))
    }

    /// The members reachable as `qualifier.` (module items, type members, or the
    /// members of a variable's guessed type).
    fn members_of(&self, qualifier: &str) -> Vec<Decl> {
        if let Some(m) = self.module_named(qualifier) {
            return m.items().into_iter().filter(|d| d.public).collect();
        }
        let type_name = if qualifier.starts_with(|c: char| c.is_ascii_uppercase()) {
            Some(qualifier.to_string())
        } else if qualifier == "self" {
            self.enclosing_type()
        } else {
            guess_type(&self.current.text, qualifier)
        };
        let Some(t) = type_name else { return Vec::new() };
        match self.type_source(&t) {
            Some(src) => {
                let local = src.uri == self.current.uri;
                src.members(&t).into_iter().filter(|d| local || d.public).collect()
            }
            None => Vec::new(),
        }
    }

    /// The type whose body contains the most recent `type Name [` line (for `self.`).
    fn enclosing_type(&self) -> Option<String> {
        let mut found = None;
        for line in self.current.text.lines() {
            let l = line.trim_start();
            let l = l.strip_prefix("public ").or_else(|| l.strip_prefix("private ")).unwrap_or(l);
            if let Some(rest) = l.strip_prefix("type ").or_else(|| l.strip_prefix("enum ")) {
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if !name.is_empty() {
                    found = Some(name);
                }
            }
        }
        found
    }

    /// Everything a bare name can refer to.
    fn visible(&self) -> Vec<Decl> {
        let mut out = self.current.items();
        for (alias, path, names) in self.current.imports() {
            if names.is_empty() {
                let module = self.module(&path);
                out.push(Decl {
                    name: alias,
                    kind: kind::MODULE,
                    signature: format!("module {}", path.join(".")),
                    doc: module.as_ref().and_then(|m| m.file.doc.clone()),
                    uri: module.as_ref().map(|m| m.uri.clone()).unwrap_or_default(),
                    start: 0,
                    end: 0,
                    public: true,
                });
            } else if let Some(m) = self.module(&path) {
                out.extend(m.items().into_iter().filter(|d| d.public && names.contains(&d.name)));
            }
        }
        if let Some(core) = self.module(&["std".into(), "core".into()]) {
            out.extend(core.items().into_iter().filter(|d| d.public));
        }
        out
    }

    fn lookup(&self, word: &str, qualifier: Option<&str>) -> Option<Decl> {
        match qualifier {
            Some(q) => self.members_of(q).into_iter().find(|d| d.name == word),
            None => self.visible().into_iter().find(|d| d.name == word),
        }
    }

    // ----- requests ------------------------------------------------------------

    pub(super) fn hover(&self, line: usize, character: usize) -> Json {
        let text = &self.current.text;
        let off = offset_of(text, line, character);
        let Some((word, qualifier)) = word_at(text, off) else { return Json::Null };
        let markdown = match self.lookup(&word, qualifier.as_deref()) {
            Some(d) => {
                let mut md = format!("```vanta\n{}\n```", d.signature);
                if let Some(doc) = &d.doc {
                    md.push_str("\n\n");
                    md.push_str(doc.trim());
                }
                md
            }
            None if qualifier.is_none() => match keyword_doc(&word) {
                Some(doc) => format!("**`{word}`**: {doc}"),
                None => return Json::Null,
            },
            None => return Json::Null,
        };
        obj(vec![("contents", obj(vec![("kind", s("markdown")), ("value", Json::Str(markdown))]))])
    }

    pub(super) fn completion(&self, line: usize, character: usize) -> Json {
        let text = &self.current.text;
        let off = offset_of(text, line, character).min(text.len());
        let line_start = text[..off].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let before = &text[line_start..off];
        let b = text.as_bytes();
        let mut word_start = off;
        while word_start > 0 && is_ident(b[word_start - 1]) {
            word_start -= 1;
        }
        let prefix = &text[word_start..off];

        // `use std.` lists the standard library modules.
        if let Some(rest) = before.trim_start().strip_prefix("use ").or_else(|| before.trim_start().strip_prefix("using ")) {
            let typed = rest.trim();
            let items = std_modules()
                .into_iter()
                .map(|m| format!("std.{m}"))
                .filter(|m| m.starts_with(typed) || typed.is_empty())
                .map(|m| {
                    // Complete the part after the last `.` the user typed.
                    let label = m[typed.rfind('.').map(|i| i + 1).unwrap_or(0)..].to_string();
                    obj(vec![("label", Json::Str(label)), ("kind", n(kind::MODULE)), ("detail", Json::Str(m))])
                })
                .collect();
            return Json::Arr(items);
        }

        let decls = match qualifier_before(text, word_start) {
            Some(q) => self.members_of(&q),
            None => {
                let mut v = self.visible();
                v.extend(KEYWORDS.iter().map(|(k, doc)| Decl {
                    name: k.to_string(),
                    kind: kind::KEYWORD,
                    signature: String::new(),
                    doc: Some(doc.to_string()),
                    uri: String::new(),
                    start: 0,
                    end: 0,
                    public: true,
                }));
                v.extend(BUILTIN_TYPES.iter().map(|(t, doc)| Decl {
                    name: t.to_string(),
                    kind: kind::STRUCT,
                    signature: String::new(),
                    doc: Some(doc.to_string()),
                    uri: String::new(),
                    start: 0,
                    end: 0,
                    public: true,
                }));
                v
            }
        };
        let mut seen = std::collections::HashSet::new();
        let items = decls
            .into_iter()
            .filter(|d| d.name.starts_with(prefix) && seen.insert(d.name.clone()))
            .map(|d| {
                let mut fields = vec![("label", Json::Str(d.name.clone())), ("kind", n(d.kind))];
                if !d.signature.is_empty() {
                    fields.push(("detail", Json::Str(d.signature.clone())));
                }
                if let Some(doc) = &d.doc {
                    fields.push(("documentation", obj(vec![("kind", s("markdown")), ("value", Json::Str(doc.trim().to_string()))])));
                }
                obj(fields)
            })
            .collect();
        Json::Arr(items)
    }

    /// Go to definition for names declared in other files (modules and types
    /// imported with `use`), and members (`io.print`, `List.push`).
    pub(super) fn definition(&self, line: usize, character: usize) -> Json {
        let text = &self.current.text;
        let off = offset_of(text, line, character);
        let Some((word, qualifier)) = word_at(text, off) else { return Json::Null };
        let Some(d) = self.lookup(&word, qualifier.as_deref()) else { return Json::Null };
        if d.uri.is_empty() {
            return Json::Null;
        }
        let target_text = if d.uri == self.current.uri {
            self.current.text.clone()
        } else {
            match uri_to_path(&d.uri).and_then(|p| std::fs::read_to_string(p).ok()) {
                Some(t) => t,
                None => return Json::Null,
            }
        };
        obj(vec![("uri", Json::Str(d.uri)), ("range", range(&target_text, d.start, d.end))])
    }
}

// ----- keywords and built-in types ----------------------------------------------

/// One-line explanations, shown on hover and in completion lists.
const KEYWORDS: &[(&str, &str)] = &[
    ("func", "declares a function: `func add(a: i32, b: i32) -> i32 [ return a + b ]`"),
    ("type", "declares a structure with fields and methods: `type Point [ x: f64, y: f64 ]`"),
    ("enum", "declares a type with a fixed set of variants, which may carry data: `enum Shape [ Circle(r: f64), Square(side: f64) ]`"),
    ("interface", "declares methods that types can implement with `impl`"),
    ("impl", "implements an interface for a type: `impl Named for Robot [ ... ]`"),
    ("mut", "marks a variable or parameter that can change: `mut count = 0`. Without `mut`, a variable keeps its first value"),
    ("const", "a value computed at compile time: `const KB = 1024`"),
    ("var", "a global variable; every access needs `unsafe`"),
    ("when", "runs a block if a condition is true (Vanta's `if`): `when (x > 0) [ ... ] else [ ... ]`"),
    ("else", "the other branch of a `when`, or the result when no rule or `match` arm applies"),
    ("while", "repeats a block while a condition is true: `while (n > 0) [ n -= 1 ]`"),
    ("each", "goes through a range or collection: `each x in xs [ ... ]`, `each i in 0..10 [ ... ]`"),
    ("in", "separates the variable from the collection in `each x in xs`"),
    ("match", "picks the arm whose pattern matches a value: `match n [ 0: \"zero\", else: \"other\" ]`"),
    ("return", "leaves the function, with a value if it has a return type"),
    ("break", "leaves the innermost loop"),
    ("continue", "skips to the next round of the innermost loop"),
    ("yield", "gives the value of a `match` arm block, an `ask` handler or a region"),
    ("fail", "returns an error from a function with an error type: `fail ParseError.Empty`"),
    ("try", "passes an error on to the caller, or gives the success value: `n = try parse(text)`"),
    ("ask", "handles an error where it happens: `n = ask parse(text) else [ yield 0 ]`; the handler sees the failure as `error`"),
    ("defer", "runs a statement when the block ends, on every exit path"),
    ("use", "imports a module: `use std.io`, `use std.collections [List, Map]`"),
    ("using", "imports a module in this script: `using std.io`, `using std.collections [List, Map]`"),
    ("module", "names the module of this file: `module tools.text`"),
    ("public", "makes a declaration visible to other packages"),
    ("private", "makes a declaration visible only in its file"),
    ("own", "a parameter that takes ownership of the argument: `func keep(own s: String)`"),
    ("ref", "a reference to a place: `each ref x in xs [ x += 1 ]`"),
    ("assert", "stops the program if a condition is false; at top level, checked at compile time"),
    ("unsafe", "a block where raw pointers, manual memory and C calls are allowed and not checked"),
    ("extern", "declares a function written in C: `extern \"abs\" func c_abs(x: i32) -> i32`"),
    ("spawn", "runs a function on another thread: `task t = spawn work(data)`"),
    ("await", "waits for a task and gives its result"),
    ("region", "a block that states how it may run, with tactics: `region sum [ ... ] -> total by [reduce]`"),
    ("claim", "temporarily takes write access to a parameter: `claim mut p [ ... ]`"),
    ("is", "tests a value against a pattern: `when (r is ok(v)) [ ... ]`"),
    ("as", "converts between number types: `x as f64`; also renames an import"),
    ("none", "the missing value of an optional type `T?`"),
    ("true", "the boolean value true"),
    ("false", "the boolean value false"),
    ("self", "the value a method is called on"),
    ("test", "declares a test, run by `vanta test`: `test \"adds\" [ assert add(1, 2) == 3 ]`"),
    ("alias", "another name for a type: `alias Bytes = span[u8]`"),
    ("with", "composition: `type Player with Position, Health [ ... ]` includes their fields and methods"),
    ("require", "a precondition of a function, checked when it is called"),
    ("ensure", "a postcondition of a function, checked when it returns"),
    ("compile", "code evaluated or selected at compile time: `compile when (target.os == \"linux\") [ ... ]`"),
    ("init", "an initializer: runs when the type is constructed, `Account(\"ada\")`"),
    ("deinit", "runs when a value is dropped"),
];

const BUILTIN_TYPES: &[(&str, &str)] = &[
    ("int", "signed 64-bit integer; use a sized type when the width matters"),
    ("float", "64-bit floating-point number"),
    ("string", "a read-only UTF-8 text view; use String for owned text"),
    ("i8", "8-bit signed integer"),
    ("i16", "16-bit signed integer"),
    ("i32", "32-bit signed integer, the default for whole numbers"),
    ("i64", "64-bit signed integer"),
    ("isize", "pointer-sized signed integer"),
    ("u8", "8-bit unsigned integer (a byte)"),
    ("u16", "16-bit unsigned integer"),
    ("u32", "32-bit unsigned integer"),
    ("u64", "64-bit unsigned integer"),
    ("usize", "pointer-sized unsigned integer, used for lengths and indexes"),
    ("f32", "32-bit floating-point number"),
    ("f64", "64-bit floating-point number, the default for numbers with a fraction"),
    ("bool", "`true` or `false`"),
    ("char", "a Unicode character: `'a'`"),
    ("str", "a read-only view of UTF-8 text: `\"hello\"`"),
    ("span", "a view of a sequence of values: `span[i32]`"),
];

fn keyword_doc(word: &str) -> Option<&'static str> {
    KEYWORDS.iter().chain(BUILTIN_TYPES).find(|(k, _)| *k == word).map(|(_, d)| *d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "use std.io\nuse std.collections [List]\n\n/// Adds two numbers.\nfunc add(a: i32, b: i32) -> i32 [\n    return a + b\n]\n\ntype Player [\n    name: str\n    hp: i32 = 100\n\n    /// True while hp is above zero.\n    func alive() -> bool = hp > 0\n]\n\nfunc main() -> i32 [\n    mut team = List[Player]()\n    hero = Player(name: \"ada\")\n    io.print(add(1, 2))\n    hero.alive()\n    return 0\n]\n";

    fn ctx() -> Context {
        Context::new("file:///tmp/vanta-lsp-test/main.va", SRC).unwrap()
    }

    fn pos(needle: &str, extra: usize) -> (usize, usize) {
        let off = SRC.find(needle).unwrap() + extra;
        let line = SRC[..off].matches('\n').count();
        let col = off - SRC[..off].rfind('\n').map(|i| i + 1).unwrap_or(0);
        (line, col)
    }

    fn hover_text(j: &Json) -> String {
        j.get("contents").get("value").str().unwrap_or("").to_string()
    }

    fn labels(j: &Json) -> Vec<String> {
        match j {
            Json::Arr(v) => v.iter().filter_map(|i| i.get("label").str().map(String::from)).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn hover_on_local_function_shows_signature_and_doc() {
        let (l, c) = pos("add(1, 2)", 1);
        let h = hover_text(&ctx().hover(l, c));
        assert!(h.contains("func add(a: i32, b: i32) -> i32"), "{h}");
        assert!(h.contains("Adds two numbers."), "{h}");
    }

    #[test]
    fn hover_on_module_function_reads_the_standard_library() {
        let (l, c) = pos("io.print", 4);
        let h = hover_text(&ctx().hover(l, c));
        assert!(h.contains("func print"), "{h}");
    }

    #[test]
    fn hover_on_method_of_a_guessed_type() {
        let (l, c) = pos("hero.alive", 6);
        let h = hover_text(&ctx().hover(l, c));
        assert!(h.contains("func alive() -> bool"), "{h}");
        assert!(h.contains("True while hp"), "{h}");
    }

    #[test]
    fn hover_on_keyword() {
        let (l, c) = pos("mut team", 1);
        assert!(hover_text(&ctx().hover(l, c)).contains("can change"));
    }

    #[test]
    fn completes_module_members() {
        let (l, c) = pos("io.print", 3);
        let items = labels(&ctx().completion(l, c));
        assert!(items.contains(&"print".to_string()) && items.contains(&"write".to_string()), "{items:?}");
    }

    #[test]
    fn completes_members_of_imported_type() {
        let ctx = Context::new("file:///tmp/vanta-lsp-test/main.va", &SRC.replace("hero.alive()", "team.")).unwrap();
        let text = SRC.replace("hero.alive()", "team.");
        let off = text.find("team.").unwrap() + 5;
        let line = text[..off].matches('\n').count();
        let col = off - text[..off].rfind('\n').unwrap() - 1;
        let items = labels(&ctx.completion(line, col));
        assert!(items.contains(&"push".to_string()) && items.contains(&"len".to_string()), "{items:?}");
    }

    #[test]
    fn completes_names_and_keywords() {
        let (l, c) = pos("io.print(add", 9);
        let items = labels(&ctx().completion(l, c));
        assert!(items.contains(&"add".to_string()), "{items:?}");
    }

    #[test]
    fn definition_jumps_into_the_standard_library() {
        let (l, c) = pos("io.print", 4);
        let d = ctx().definition(l, c);
        assert!(d.get("uri").str().unwrap_or("").ends_with("stdlib/io.va"), "{d:?}");
    }

    #[test]
    fn guesses_types_from_declarations() {
        assert_eq!(guess_type("    mut team = List[Player]()\n", "team").as_deref(), Some("List"));
        assert_eq!(guess_type("    p: Point = [1.0, 2.0]\n", "p").as_deref(), Some("Point"));
        assert_eq!(guess_type("    n = 5\n", "n"), None);
    }
}
