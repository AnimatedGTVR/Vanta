//! `vanta lsp`: a language server over stdin/stdout (JSON-RPC 2.0, LSP 3.17).
//!
//! Supported:
//! - diagnostics: syntax errors while typing; full type and ownership
//!   checking of the project when a file is opened or saved
//! - document symbols (outline)
//! - formatting (the same formatter as `vanta fmt`)
//! - hover: signatures and `///` docs, and short explanations of keywords
//! - completion: names, keywords, module members after `io.`, type members
//!   after `List.` or a variable, and module names after `use std.`
//! - go to definition, also into imported modules and the standard library
//!
//! Hover, completion and cross-file definitions are in `info.rs`.

mod info;

use std::collections::{BTreeMap, HashMap};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use crate::diag::{Diagnostic, FileId, Severity};
use crate::syntax::ast::ItemKind;
use crate::syntax::{lexer, parser};

// ----- a small JSON value ----------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub fn get(&self, key: &str) -> &Json {
        static NULL: Json = Json::Null;
        match self {
            Json::Obj(m) => m.get(key).unwrap_or(&NULL),
            _ => &NULL,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    out.push_str(&format!("{}", *n as i64));
                } else {
                    out.push_str(&format!("{n}"));
                }
            }
            Json::Str(s) => out.push_str(&crate::term::json_escape(s)),
            Json::Arr(a) => {
                out.push('[');
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.write(out);
                }
                out.push(']');
            }
            Json::Obj(m) => {
                out.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&crate::term::json_escape(k));
                    out.push(':');
                    v.write(out);
                }
                out.push('}');
            }
        }
    }
}

pub fn parse_json(text: &str) -> Result<Json, String> {
    let mut p = JsonParser { s: text.as_bytes(), i: 0, depth: 0 };
    let v = p.value()?;
    p.ws();
    if p.i != p.s.len() {
        return Err("trailing characters after JSON value".into());
    }
    Ok(v)
}

struct JsonParser<'a> {
    s: &'a [u8],
    i: usize,
    depth: u32,
}

impl JsonParser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        self.depth += 1;
        if self.depth > 128 {
            return Err("JSON nested too deeply".into());
        }
        let v = match self.s.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                } else {
                    loop {
                        self.ws();
                        let Json::Str(k) = self.string()? else { unreachable!() };
                        self.ws();
                        if self.s.get(self.i) != Some(&b':') {
                            return Err("expected `:`".into());
                        }
                        self.i += 1;
                        let v = self.value()?;
                        m.insert(k, v);
                        self.ws();
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b'}') => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err("expected `,` or `}`".into()),
                        }
                    }
                }
                Json::Obj(m)
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        a.push(self.value()?);
                        self.ws();
                        match self.s.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err("expected `,` or `]`".into()),
                        }
                    }
                }
                Json::Arr(a)
            }
            Some(b'"') => self.string()?,
            Some(b't') if self.s[self.i..].starts_with(b"true") => {
                self.i += 4;
                Json::Bool(true)
            }
            Some(b'f') if self.s[self.i..].starts_with(b"false") => {
                self.i += 5;
                Json::Bool(false)
            }
            Some(b'n') if self.s[self.i..].starts_with(b"null") => {
                self.i += 4;
                Json::Null
            }
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let start = self.i;
                self.i += 1;
                while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.s[start..self.i]).map_err(|_| "bad number")?;
                Json::Num(t.parse().map_err(|_| format!("bad number `{t}`"))?)
            }
            _ => return Err("unexpected character in JSON".into()),
        };
        self.depth -= 1;
        Ok(v)
    }
    fn string(&mut self) -> Result<Json, String> {
        if self.s.get(self.i) != Some(&b'"') {
            return Err("expected a string".into());
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(&c) = self.s.get(self.i) else { return Err("unterminated string".into()) };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else { return Err("bad escape".into()) };
                    self.i += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut code = self.hex4()?;
                            if (0xD800..0xDC00).contains(&code) && self.s[self.i..].starts_with(b"\\u") {
                                self.i += 2;
                                let low = self.hex4()?;
                                code = 0x10000 + ((code - 0xD800) << 10) + (low.wrapping_sub(0xDC00) & 0x3FF);
                            }
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err("bad escape".into()),
                    }
                }
                _ => {
                    // Copy the whole UTF-8 sequence.
                    let start = self.i - 1;
                    let len = match c {
                        0..=0x7F => 1,
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        _ => 4,
                    };
                    let end = (start + len).min(self.s.len());
                    out.push_str(std::str::from_utf8(&self.s[start..end]).map_err(|_| "invalid UTF-8")?);
                    self.i = end;
                }
            }
        }
        Ok(Json::Str(out))
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let t = self.s.get(self.i..self.i + 4).ok_or("bad \\u escape")?;
        self.i += 4;
        u32::from_str_radix(std::str::from_utf8(t).map_err(|_| "bad \\u escape")?, 16).map_err(|_| "bad \\u escape".into())
    }
}

fn obj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}

fn n(v: usize) -> Json {
    Json::Num(v as f64)
}

// ----- positions ---------------------------------------------------------------

/// LSP positions count UTF-16 code units.
fn position(text: &str, offset: usize) -> Json {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let character: usize = text[line_start..offset].chars().map(char::len_utf16).sum();
    obj(vec![("line", n(line)), ("character", n(character))])
}

fn offset_of(text: &str, line: usize, character: usize) -> usize {
    let mut off = 0;
    for (i, l) in text.split_inclusive('\n').enumerate() {
        if i == line {
            let mut units = 0;
            for (bi, c) in l.char_indices() {
                if units >= character {
                    return off + bi;
                }
                units += c.len_utf16();
            }
            return off + l.trim_end_matches('\n').len();
        }
        off += l.len();
    }
    text.len()
}

fn range(text: &str, start: u32, end: u32) -> Json {
    obj(vec![("start", position(text, start as usize)), ("end", position(text, end as usize))])
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let mut decoded = Vec::new();
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16) {
                decoded.push(v);
                i += 3;
                continue;
            }
        }
        decoded.push(b[i]);
        i += 1;
    }
    let p = String::from_utf8(decoded).ok()?;
    // file:///C:/x on Windows.
    let p = if cfg!(windows) { p.trim_start_matches('/').to_string() } else { p };
    Some(PathBuf::from(p))
}

fn path_to_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for c in s.chars() {
        match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '/' | '-' | '_' | '.' | '~' | ':' => out.push(c),
            _ => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    out
}

// ----- the server ----------------------------------------------------------------

struct Server {
    docs: HashMap<String, String>,
    /// URIs that had diagnostics last time, so they can be cleared.
    published: Vec<String>,
}

fn read_message(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok();
        }
    }
    let Some(len) = len else { return Ok(Some(String::new())) };
    if len > 64 * 1024 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too large"));
    }
    let mut buf = vec![0; len];
    input.read_exact(&mut buf)?;
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

fn send(out: &mut impl Write, msg: &Json) {
    let mut body = String::new();
    msg.write(&mut body);
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
    let _ = out.flush();
}

fn diag_json(d: &Diagnostic, text: &str) -> Option<Json> {
    let label = d.primary.as_ref()?;
    let severity = match d.severity {
        Severity::Error => 1,
        Severity::Warning => 2,
        Severity::Note => 3,
    };
    let mut message = d.message.clone();
    if !label.text.is_empty() {
        message.push_str(&format!(": {}", label.text));
    }
    for h in &d.help {
        message.push_str(&format!("\nhelp: {h}"));
    }
    Some(obj(vec![
        ("range", range(text, label.span.start, label.span.end)),
        ("severity", n(severity)),
        ("code", s(d.code)),
        ("source", s("vanta")),
        ("message", Json::Str(message)),
    ]))
}

impl Server {
    /// Syntax diagnostics for an unsaved buffer.
    fn syntax_diagnostics(&self, uri: &str) -> Vec<Json> {
        let Some(text) = self.docs.get(uri) else { return Vec::new() };
        match lexer::lex(text, FileId(0)) {
            Err(d) => diag_json(&d, text).into_iter().collect(),
            Ok(lexed) => {
                let (_, diags) = parser::parse(text, &lexed, FileId(0));
                diags.iter().filter_map(|d| diag_json(d, text)).collect()
            }
        }
    }

    /// Full checking of the project (or file) on disk.
    fn check(&mut self, uri: &str, out: &mut impl Write) {
        let Some(path) = uri_to_path(uri) else { return };
        let target = match crate::pkg::manifest::find_manifest_path(path.parent().unwrap_or(Path::new("."))) {
            Some(m) => m.parent().map(Path::to_path_buf).unwrap_or(path.clone()),
            None => path.clone(),
        };
        let req = crate::build::Request {
            path: target,
            profile: crate::pkg::manifest::Profile::debug_defaults(),
            target: crate::pkg::manifest::BuildTarget::Native,
            kind: crate::build::Kind::Executable,
            offline: true,
            locked: false,
            cc: None,
            emit_c: false,
            check_only: true,
        };
        let term = crate::term::Term::plain();
        let (diags, sources) = match crate::build::build(&req, &term) {
            Ok(o) => (o.diagnostics, o.sources),
            Err(crate::build::BuildError::Diagnostics(o)) => (o.diagnostics, o.sources),
            Err(_) => {
                let syntax = self.syntax_diagnostics(uri);
                publish(out, uri, syntax);
                return;
            }
        };
        let mut by_file: BTreeMap<String, Vec<Json>> = BTreeMap::new();
        by_file.insert(uri.to_string(), Vec::new());
        for d in &diags.list {
            let Some(label) = &d.primary else { continue };
            let file = sources.get(label.file);
            let u = path_to_uri(&file.path);
            if let Some(j) = diag_json(d, &file.text) {
                by_file.entry(u).or_default().push(j);
            }
        }
        for old in std::mem::take(&mut self.published) {
            by_file.entry(old).or_default();
        }
        for (u, list) in by_file {
            if !list.is_empty() {
                self.published.push(u.clone());
            }
            publish(out, &u, list);
        }
    }

    fn symbols(&self, uri: &str) -> Json {
        let Some(text) = self.docs.get(uri) else { return Json::Arr(Vec::new()) };
        let Ok(lexed) = lexer::lex(text, FileId(0)) else { return Json::Arr(Vec::new()) };
        let (file, _) = parser::parse(text, &lexed, FileId(0));
        let mut out = Vec::new();
        for item in &file.items {
            let (name, kind) = match &item.kind {
                ItemKind::Func(f) => (f.name.clone(), 12),
                ItemKind::Type(t) => (t.name.clone(), 23),
                ItemKind::Enum(e) => (e.name.clone(), 10),
                ItemKind::Interface(i) => (i.name.clone(), 11),
                ItemKind::Alias { name, .. } => (name.clone(), 26),
                ItemKind::Const { name, .. } => (name.clone(), 14),
                ItemKind::Var { name, .. } => (name.clone(), 13),
                ItemKind::Test { name, .. } => (crate::syntax::ast::Ident { name: format!("test {name}"), span: item.span }, 12),
                _ => continue,
            };
            out.push(obj(vec![
                ("name", Json::Str(name.name.clone())),
                ("kind", n(kind)),
                ("range", range(text, item.span.start, item.span.end)),
                ("selectionRange", range(text, name.span.start, name.span.end)),
            ]));
        }
        Json::Arr(out)
    }

    fn definition(&self, uri: &str, line: usize, character: usize) -> Json {
        let Some(text) = self.docs.get(uri) else { return Json::Null };
        let off = offset_of(text, line, character);
        let bytes = text.as_bytes();
        let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let mut a = off;
        while a > 0 && is_id(bytes[a - 1]) {
            a -= 1;
        }
        let mut b = off;
        while b < bytes.len() && is_id(bytes[b]) {
            b += 1;
        }
        if a == b {
            return Json::Null;
        }
        let word = &text[a..b];
        let Ok(lexed) = lexer::lex(text, FileId(0)) else { return Json::Null };
        let (file, _) = parser::parse(text, &lexed, FileId(0));
        for item in &file.items {
            let name = match &item.kind {
                ItemKind::Func(f) => &f.name,
                ItemKind::Type(t) => &t.name,
                ItemKind::Enum(e) => &e.name,
                ItemKind::Interface(i) => &i.name,
                ItemKind::Alias { name, .. } | ItemKind::Const { name, .. } | ItemKind::Var { name, .. } => name,
                _ => continue,
            };
            if name.name == word {
                return obj(vec![("uri", s(uri)), ("range", range(text, name.span.start, name.span.end))]);
            }
        }
        Json::Null
    }

    /// Hover, completion and definitions for an open document.
    fn context(&self, uri: &str) -> Option<info::Context> {
        info::Context::new(uri, self.docs.get(uri)?)
    }

    fn format(&self, uri: &str) -> Json {
        let Some(text) = self.docs.get(uri) else { return Json::Null };
        match crate::fmt::format_source(text) {
            Ok(f) if &f != text => Json::Arr(vec![obj(vec![("range", range(text, 0, text.len() as u32)), ("newText", Json::Str(f))])]),
            _ => Json::Arr(Vec::new()),
        }
    }
}

/// The `position` of a request: (line, character).
fn position_of(params: &Json) -> (usize, usize) {
    let pos = params.get("position");
    (pos.get("line").num().unwrap_or(0.0) as usize, pos.get("character").num().unwrap_or(0.0) as usize)
}

fn publish(out: &mut impl Write, uri: &str, diagnostics: Vec<Json>) {
    send(
        out,
        &obj(vec![
            ("jsonrpc", s("2.0")),
            ("method", s("textDocument/publishDiagnostics")),
            ("params", obj(vec![("uri", s(uri)), ("diagnostics", Json::Arr(diagnostics))])),
        ]),
    );
}

pub fn run() -> i32 {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut server = Server { docs: HashMap::new(), published: Vec::new() };
    let mut shutdown = false;
    loop {
        let msg = match read_message(&mut input) {
            Ok(Some(m)) => m,
            Ok(None) => return if shutdown { 0 } else { 1 },
            Err(_) => return 1,
        };
        let Ok(req) = parse_json(&msg) else { continue };
        let method = req.get("method").str().unwrap_or("").to_string();
        let id = req.get("id").clone();
        let params = req.get("params");
        let uri = params.get("textDocument").get("uri").str().unwrap_or("").to_string();
        let reply = |out: &mut io::StdoutLock, result: Json| {
            send(out, &obj(vec![("jsonrpc", s("2.0")), ("id", id.clone()), ("result", result)]));
        };
        match method.as_str() {
            "initialize" => {
                let caps = obj(vec![
                    ("textDocumentSync", obj(vec![("openClose", Json::Bool(true)), ("change", n(1)), ("save", obj(vec![("includeText", Json::Bool(false))]))])),
                    ("documentSymbolProvider", Json::Bool(true)),
                    ("documentFormattingProvider", Json::Bool(true)),
                    ("definitionProvider", Json::Bool(true)),
                    ("hoverProvider", Json::Bool(true)),
                    ("completionProvider", obj(vec![("triggerCharacters", Json::Arr(vec![s(".")]))])),
                ]);
                reply(&mut out, obj(vec![("capabilities", caps), ("serverInfo", obj(vec![("name", s("vanta")), ("version", s(crate::cli::VERSION))]))]));
            }
            "initialized" => {}
            "shutdown" => {
                shutdown = true;
                reply(&mut out, Json::Null);
            }
            "exit" => return if shutdown { 0 } else { 1 },
            "textDocument/didOpen" => {
                let text = params.get("textDocument").get("text").str().unwrap_or("").to_string();
                server.docs.insert(uri.clone(), text);
                server.check(&uri, &mut out);
            }
            "textDocument/didChange" => {
                if let Json::Arr(changes) = params.get("contentChanges") {
                    if let Some(last) = changes.last() {
                        if let Some(t) = last.get("text").str() {
                            server.docs.insert(uri.clone(), t.to_string());
                        }
                    }
                }
                let d = server.syntax_diagnostics(&uri);
                publish(&mut out, &uri, d);
            }
            "textDocument/didSave" => server.check(&uri, &mut out),
            "textDocument/didClose" => {
                server.docs.remove(&uri);
            }
            "textDocument/documentSymbol" => {
                let r = server.symbols(&uri);
                reply(&mut out, r);
            }
            "textDocument/formatting" => {
                let r = server.format(&uri);
                reply(&mut out, r);
            }
            "textDocument/definition" => {
                let (line, character) = position_of(params);
                let mut r = server.definition(&uri, line, character);
                if r == Json::Null {
                    r = server.context(&uri).map(|c| c.definition(line, character)).unwrap_or(Json::Null);
                }
                reply(&mut out, r);
            }
            "textDocument/hover" => {
                let (line, character) = position_of(params);
                let r = server.context(&uri).map(|c| c.hover(line, character)).unwrap_or(Json::Null);
                reply(&mut out, r);
            }
            "textDocument/completion" => {
                let (line, character) = position_of(params);
                let r = server.context(&uri).map(|c| c.completion(line, character)).unwrap_or(Json::Arr(Vec::new()));
                reply(&mut out, r);
            }
            _ => {
                // Unknown requests get "method not found"; notifications are ignored.
                if id != Json::Null {
                    send(
                        &mut out,
                        &obj(vec![
                            ("jsonrpc", s("2.0")),
                            ("id", id.clone()),
                            ("error", obj(vec![("code", Json::Num(-32601.0)), ("message", s("method not supported"))])),
                        ]),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip() {
        let v = parse_json(r#"{"a":[1,2.5,"x\u00e9\n"],"b":null,"c":true}"#).unwrap();
        assert_eq!(v.get("a"), &Json::Arr(vec![Json::Num(1.0), Json::Num(2.5), Json::Str("xé\n".into())]));
        let mut out = String::new();
        v.write(&mut out);
        assert_eq!(parse_json(&out).unwrap(), v);
        assert!(parse_json("[1,").is_err());
        assert!(parse_json(&"[".repeat(500)).is_err());
    }

    #[test]
    fn utf16_positions() {
        let text = "a\n€x";
        assert_eq!(position(text, text.len()), obj(vec![("line", n(1)), ("character", n(2))]));
        assert_eq!(offset_of(text, 1, 1), 5);
    }

    #[test]
    fn uris() {
        if !cfg!(windows) {
            assert_eq!(uri_to_path("file:///tmp/a%20b.va").unwrap(), PathBuf::from("/tmp/a b.va"));
            assert_eq!(path_to_uri(Path::new("/tmp/a b.va")), "file:///tmp/a%20b.va");
        }
    }
}
