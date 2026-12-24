//! A small, strict TOML reader and writer for manifests, lockfiles and config.
//!
//! Supported: comments, bare/quoted/dotted keys, `[table]`, `[a.b]`,
//! `[[array.of.tables]]`, basic and literal strings (single- and multi-line,
//! with every TOML escape), decimal/hex/octal/binary integers, floats
//! (including `inf` and `nan`), booleans, arrays (multi-line, trailing comma)
//! and inline tables. Dates and times are rejected with a clear error: no Vanta
//! file uses them.
//!
//! Every value and key keeps its line and column so callers can point
//! diagnostics at it. [`parse`] also records the byte span of each statement,
//! which [`upsert_entry`] and [`remove_entry`] use to edit a document
//! surgically: one line changes, and the user's comments and layout survive.
//!
//! [`to_string`] writes a [`Table`] back out deterministically (entries in
//! insertion order), which is how lockfiles are produced.

use std::fmt;
use std::ops::Range;

/// A 1-based line and column (columns count characters, not bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Array(Array),
    Table(Table),
}

/// A value with the position where it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub value: Value,
    pub pos: Pos,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Array {
    pub items: Vec<Item>,
    /// Built with `[[header]]` sections (and so extensible by more of them).
    pub of_tables: bool,
}

/// How a table came to exist; decides whether it may be extended later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableKind {
    /// Created as the parent of a `[a.b]` header or by a writer.
    #[default]
    Implicit,
    /// Defined by its own `[header]` or `[[header]]`.
    Header,
    /// Created by a dotted key such as `a.b = 1`.
    Dotted,
    /// An inline `{ ... }` table: closed once written.
    Inline,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub entries: Vec<Entry>,
    pub pos: Pos,
    pub kind: TableKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub key_pos: Pos,
    pub item: Item,
}

/// The kind of a top-level statement in a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatementKind {
    Table,
    ArrayTable,
    KeyValue,
}

/// One top-level line (or multi-line value) of a document, for editing.
#[derive(Clone, Debug, PartialEq)]
pub struct Statement {
    pub kind: StatementKind,
    /// The header path in effect (for a header, the header itself).
    pub table: Vec<String>,
    /// The key path of a key/value statement; empty for headers.
    pub key: Vec<String>,
    /// From the start of the statement's line to just after its line ending.
    pub span: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub root: Table,
    pub statements: Vec<Statement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub pos: Pos,
    pub message: String,
    pub help: Option<String>,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.pos.line, self.pos.column, self.message)
    }
}

impl Value {
    /// The TOML name of this value's type, for error messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::String(_) => "a string",
            Value::Integer(_) => "an integer",
            Value::Float(_) => "a float",
            Value::Boolean(_) => "a boolean",
            Value::Array(_) => "an array",
            Value::Table(_) => "a table",
        }
    }
}

impl Item {
    pub fn as_str(&self) -> Option<&str> {
        match &self.value {
            Value::String(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_integer(&self) -> Option<i64> {
        match self.value {
            Value::Integer(i) => Some(i),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self.value {
            Value::Boolean(b) => Some(b),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Array> {
        match &self.value {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_table(&self) -> Option<&Table> {
        match &self.value {
            Value::Table(t) => Some(t),
            _ => None,
        }
    }
}

impl Table {
    pub fn new() -> Table {
        Table::default()
    }

    pub fn get(&self, key: &str) -> Option<&Item> {
        self.entries.iter().find(|e| e.key == key).map(|e| &e.item)
    }

    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }

    fn index_of(&self, key: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.key == key)
    }

    /// Appends or replaces `key` (writer helper; positions are left default).
    pub fn insert(&mut self, key: &str, value: Value) {
        let item = Item {
            value,
            pos: Pos::default(),
        };
        match self.index_of(key) {
            Some(i) => self.entries[i].item = item,
            None => self.entries.push(Entry {
                key: key.to_string(),
                key_pos: Pos::default(),
                item,
            }),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Parses a whole document.
pub fn parse(source: &str) -> Result<Document, ParseError> {
    let mut parser = Parser::new(source);
    parser.document()
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    i: usize,
    line_starts: Vec<usize>,
}

type Key = Vec<(String, Pos)>;

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Parser<'a> {
        let mut line_starts = vec![0];
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Parser {
            src,
            bytes: src.as_bytes(),
            i: 0,
            line_starts,
        }
    }

    fn pos_at(&self, offset: usize) -> Pos {
        let line = match self.line_starts.binary_search(&offset) {
            Ok(l) => l,
            Err(l) => l - 1,
        };
        let start = self.line_starts[line];
        let column = self.src[start..offset.min(self.src.len())].chars().count() + 1;
        Pos {
            line: line + 1,
            column,
        }
    }

    fn pos(&self) -> Pos {
        self.pos_at(self.i)
    }

    fn error_at<T>(&self, offset: usize, message: impl Into<String>) -> Result<T, ParseError> {
        Err(ParseError {
            pos: self.pos_at(offset),
            message: message.into(),
            help: None,
        })
    }

    fn error_help<T>(
        &self,
        offset: usize,
        message: impl Into<String>,
        help: impl Into<String>,
    ) -> Result<T, ParseError> {
        Err(ParseError {
            pos: self.pos_at(offset),
            message: message.into(),
            help: Some(help.into()),
        })
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.i).copied()
    }

    fn peek_at(&self, n: usize) -> Option<u8> {
        self.bytes.get(self.i + n).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        self.src[self.i..].starts_with(s)
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.i..].chars().next()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.i += 1;
        }
    }

    fn skip_comment(&mut self) -> Result<(), ParseError> {
        if self.peek() == Some(b'#') {
            while let Some(c) = self.peek_char() {
                if c == '\n' || self.starts_with("\r\n") {
                    break;
                }
                if (c < ' ' && c != '\t') || c == '\x7f' {
                    return self.error_at(self.i, "control characters are not allowed in comments");
                }
                self.i += c.len_utf8();
            }
        }
        Ok(())
    }

    /// Consumes a newline; returns false if there is none here.
    fn newline(&mut self) -> bool {
        if self.peek() == Some(b'\n') {
            self.i += 1;
            true
        } else if self.starts_with("\r\n") {
            self.i += 2;
            true
        } else {
            false
        }
    }

    /// Skips whitespace, comments and newlines (inside arrays and between statements).
    fn skip_trivia(&mut self) -> Result<(), ParseError> {
        loop {
            self.skip_ws();
            self.skip_comment()?;
            if !self.newline() {
                if self.peek() == Some(b'\r') {
                    return self.error_at(self.i, "stray carriage return (expected `\\r\\n`)");
                }
                return Ok(());
            }
        }
    }

    fn line_end(&mut self, what: &str) -> Result<(), ParseError> {
        self.skip_ws();
        self.skip_comment()?;
        if self.i >= self.bytes.len() || self.newline() {
            return Ok(());
        }
        self.error_help(
            self.i,
            format!(
                "unexpected `{}` after {what}",
                self.peek_char().unwrap_or(' ')
            ),
            "each key/value pair and table header must be on its own line",
        )
    }

    fn document(&mut self) -> Result<Document, ParseError> {
        if self.starts_with("\u{feff}") {
            self.i += 3;
        }
        let mut root = Table {
            kind: TableKind::Header,
            pos: Pos { line: 1, column: 1 },
            ..Table::default()
        };
        let mut statements = Vec::new();
        let mut current: Vec<String> = Vec::new();
        loop {
            self.skip_trivia()?;
            if self.i >= self.bytes.len() {
                break;
            }
            let line_start = self.src[..self.i].rfind('\n').map_or(0, |n| n + 1);
            if self.peek() == Some(b'[') {
                let array = self.peek_at(1) == Some(b'[');
                let open = self.i;
                self.i += if array { 2 } else { 1 };
                self.skip_ws();
                let key = self.key()?;
                self.skip_ws();
                let close = if array { "]]" } else { "]" };
                if !self.starts_with(close) {
                    return self.error_help(
                        self.i,
                        format!("expected `{close}` to close the table header"),
                        "table headers look like `[name]` or `[[name]]`",
                    );
                }
                self.i += close.len();
                open_table(&mut root, &key, array, self.pos_at(open))?;
                current = key.iter().map(|(k, _)| k.clone()).collect();
                self.line_end("a table header")?;
                statements.push(Statement {
                    kind: if array {
                        StatementKind::ArrayTable
                    } else {
                        StatementKind::Table
                    },
                    table: current.clone(),
                    key: Vec::new(),
                    span: line_start..self.i,
                });
            } else {
                let key = self.key()?;
                self.skip_ws();
                if self.peek() != Some(b'=') {
                    return self.error_help(
                        self.i,
                        format!("expected `=` after the key `{}`", join_key(&key)),
                        "entries look like `key = value`",
                    );
                }
                self.i += 1;
                self.skip_ws();
                let item = self.value()?;
                let table = current_table(&mut root, &current);
                insert_dotted(table, &key, item)?;
                self.line_end("a value")?;
                statements.push(Statement {
                    kind: StatementKind::KeyValue,
                    table: current.clone(),
                    key: key.into_iter().map(|(k, _)| k).collect(),
                    span: line_start..self.i,
                });
            }
        }
        Ok(Document { root, statements })
    }

    fn key(&mut self) -> Result<Key, ParseError> {
        let mut parts = Vec::new();
        loop {
            let start = self.i;
            let pos = self.pos();
            let name = match self.peek() {
                Some(b'"') => {
                    if self.starts_with("\"\"\"") {
                        return self.error_at(start, "multi-line strings cannot be used as keys");
                    }
                    self.basic_string()?
                }
                Some(b'\'') => {
                    if self.starts_with("'''") {
                        return self.error_at(start, "multi-line strings cannot be used as keys");
                    }
                    self.literal_string()?
                }
                _ => {
                    while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                    {
                        self.i += 1;
                    }
                    if self.i == start {
                        let found = match self.peek_char() {
                            Some(c) if c == '\n' || c == '\r' => "end of line".to_string(),
                            Some(c) => format!("`{c}`"),
                            None => "end of file".to_string(),
                        };
                        return self.error_help(
                            start,
                            format!("expected a key, found {found}"),
                            "bare keys may use A-Z, a-z, 0-9, `_` and `-`; quote any other key",
                        );
                    }
                    self.src[start..self.i].to_string()
                }
            };
            parts.push((name, pos));
            self.skip_ws();
            if self.peek() == Some(b'.') {
                self.i += 1;
                self.skip_ws();
            } else {
                return Ok(parts);
            }
        }
    }

    fn value(&mut self) -> Result<Item, ParseError> {
        let pos = self.pos();
        let start = self.i;
        let value = match self.peek() {
            Some(b'"') => {
                if self.starts_with("\"\"\"") {
                    Value::String(self.multiline_basic()?)
                } else {
                    Value::String(self.basic_string()?)
                }
            }
            Some(b'\'') => {
                if self.starts_with("'''") {
                    Value::String(self.multiline_literal()?)
                } else {
                    Value::String(self.literal_string()?)
                }
            }
            Some(b'[') => Value::Array(self.array()?),
            Some(b'{') => Value::Table(self.inline_table()?),
            Some(c) if c.is_ascii_digit() || c == b'+' || c == b'-' => self.number()?,
            Some(_) => {
                let word_end = self.src[self.i..]
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .map_or(self.src.len(), |n| self.i + n);
                let word = &self.src[self.i..word_end];
                match word {
                    "true" => {
                        self.i = word_end;
                        Value::Boolean(true)
                    }
                    "false" => {
                        self.i = word_end;
                        Value::Boolean(false)
                    }
                    "inf" | "nan" => self.number()?,
                    "" => {
                        return self.error_at(
                            start,
                            format!(
                                "expected a value, found `{}`",
                                self.peek_char().unwrap_or(' ')
                            ),
                        );
                    }
                    _ => {
                        return self.error_help(
                            start,
                            format!("expected a value, found `{word}`"),
                            format!("strings must be quoted: \"{word}\""),
                        );
                    }
                }
            }
            None => return self.error_at(start, "expected a value, found end of file"),
        };
        Ok(Item { value, pos })
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'+' | b'-' | b':'))
        {
            self.i += 1;
        }
        let text = &self.src[start..self.i];
        let looks_like_date = text.contains(':')
            || (text.len() >= 5
                && text.as_bytes()[..4].iter().all(u8::is_ascii_digit)
                && text.as_bytes()[4] == b'-');
        if looks_like_date {
            return self.error_help(
                start,
                "dates and times are not supported",
                "write the date as a string, e.g. \"2026-01-01\"",
            );
        }
        let (negative, body) = match text.as_bytes()[0] {
            b'+' => (false, &text[1..]),
            b'-' => (true, &text[1..]),
            _ => (false, text),
        };
        let bad = |p: &Parser, msg: &str| p.error_at::<Value>(start, format!("{msg}: `{text}`"));
        match body {
            "inf" => {
                return Ok(Value::Float(if negative {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }));
            }
            "nan" => return Ok(Value::Float(f64::NAN)),
            _ => {}
        }
        for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
            if let Some(digits) = body.strip_prefix(prefix) {
                if text.len() != body.len() {
                    return bad(
                        self,
                        "signs are not allowed on hexadecimal, octal or binary integers",
                    );
                }
                if !underscores_ok(digits, |c| c.is_digit(radix)) {
                    return bad(self, "invalid integer");
                }
                let clean: String = digits.chars().filter(|c| *c != '_').collect();
                return match i64::from_str_radix(&clean, radix) {
                    Ok(n) => Ok(Value::Integer(n)),
                    Err(_) => bad(self, "integer out of range"),
                };
            }
        }
        let is_float = body.contains(['.', 'e', 'E']);
        if is_float {
            let (mantissa, exponent) = match body.find(['e', 'E']) {
                Some(e) => (&body[..e], Some(&body[e + 1..])),
                None => (body, None),
            };
            let (int_part, frac) = match mantissa.split_once('.') {
                Some((i, f)) => (i, Some(f)),
                None => (mantissa, None),
            };
            let digit = |c: char| c.is_ascii_digit();
            let mut ok = underscores_ok(int_part, digit)
                && !(int_part.len() > 1 && int_part.starts_with('0'));
            if let Some(f) = frac {
                ok &= underscores_ok(f, digit);
            }
            if let Some(e) = exponent {
                let e = e.strip_prefix(['+', '-']).unwrap_or(e);
                ok &= underscores_ok(e, digit);
            }
            if !ok {
                return bad(self, "invalid float");
            }
            let clean: String = text.chars().filter(|c| *c != '_').collect();
            return match clean.parse::<f64>() {
                Ok(f) => Ok(Value::Float(f)),
                Err(_) => bad(self, "invalid float"),
            };
        }
        if !underscores_ok(body, |c| c.is_ascii_digit()) {
            return bad(self, "invalid number");
        }
        if body.len() > 1 && body.starts_with('0') {
            return self.error_help(
                start,
                format!("leading zeros are not allowed: `{text}`"),
                "use `0o` for octal numbers",
            );
        }
        let clean: String = text.chars().filter(|c| *c != '_').collect();
        match clean.parse::<i64>() {
            Ok(n) => Ok(Value::Integer(n)),
            Err(_) => bad(self, "integer out of range"),
        }
    }

    fn array(&mut self) -> Result<Array, ParseError> {
        let open = self.i;
        self.i += 1;
        let mut items = Vec::new();
        loop {
            self.skip_trivia()?;
            match self.peek() {
                Some(b']') => {
                    self.i += 1;
                    return Ok(Array {
                        items,
                        of_tables: false,
                    });
                }
                None => return self.error_at(open, "unclosed array (missing `]`)"),
                _ => {}
            }
            items.push(self.value()?);
            self.skip_trivia()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {}
                None => return self.error_at(open, "unclosed array (missing `]`)"),
                Some(_) => {
                    return self.error_help(
                        self.i,
                        format!(
                            "expected `,` or `]` in array, found `{}`",
                            self.peek_char().unwrap_or(' ')
                        ),
                        "separate array elements with commas",
                    );
                }
            }
        }
    }

    fn inline_table(&mut self) -> Result<Table, ParseError> {
        let open = self.i;
        let mut table = Table {
            pos: self.pos(),
            kind: TableKind::Dotted,
            entries: Vec::new(),
        };
        self.i += 1;
        loop {
            self.skip_trivia()?;
            match self.peek() {
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return self.error_at(open, "unclosed inline table (missing `}`)"),
                _ => {}
            }
            let key = self.key()?;
            self.skip_ws();
            if self.peek() != Some(b'=') {
                return self.error_at(
                    self.i,
                    format!("expected `=` after the key `{}`", join_key(&key)),
                );
            }
            self.i += 1;
            self.skip_ws();
            let item = self.value()?;
            insert_dotted(&mut table, &key, item)?;
            self.skip_trivia()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {}
                None => return self.error_at(open, "unclosed inline table (missing `}`)"),
                Some(_) => {
                    return self.error_help(
                        self.i,
                        format!(
                            "expected `,` or `}}` in inline table, found `{}`",
                            self.peek_char().unwrap_or(' ')
                        ),
                        "separate inline table entries with commas",
                    );
                }
            }
        }
        freeze(&mut table);
        Ok(table)
    }

    fn basic_string(&mut self) -> Result<String, ParseError> {
        let open = self.i;
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek_char() else {
                return self.error_at(open, "unterminated string (missing `\"`)");
            };
            match c {
                '"' => {
                    self.i += 1;
                    return Ok(out);
                }
                '\\' => out.push(self.escape()?),
                '\n' | '\r' => {
                    return self.error_help(
                        open,
                        "unterminated string (missing `\"` before the end of the line)",
                        "use `\"\"\"` for multi-line strings",
                    );
                }
                c if is_control(c) => {
                    return self.error_at(self.i, "control characters must be escaped in strings");
                }
                c => {
                    out.push(c);
                    self.i += c.len_utf8();
                }
            }
        }
    }

    fn escape(&mut self) -> Result<char, ParseError> {
        let at = self.i;
        self.i += 1;
        let Some(c) = self.peek_char() else {
            return self.error_at(at, "unterminated escape sequence");
        };
        self.i += c.len_utf8();
        let simple = match c {
            'b' => Some('\u{8}'),
            't' => Some('\t'),
            'n' => Some('\n'),
            'f' => Some('\u{c}'),
            'r' => Some('\r'),
            'e' => Some('\u{1b}'),
            '"' => Some('"'),
            '\\' => Some('\\'),
            _ => None,
        };
        if let Some(s) = simple {
            return Ok(s);
        }
        let digits = match c {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => {
                return self.error_help(
                    at,
                    format!("invalid escape sequence `\\{c}`"),
                    "write `\\\\` for a backslash, or use a literal string ('...')",
                );
            }
        };
        let hex = self.src.get(self.i..self.i + digits).unwrap_or("");
        if hex.len() != digits || !hex.chars().all(|h| h.is_ascii_hexdigit()) {
            return self.error_at(at, format!("`\\{c}` needs {digits} hexadecimal digits"));
        }
        self.i += digits;
        let code = u32::from_str_radix(hex, 16).unwrap_or(u32::MAX);
        match char::from_u32(code) {
            Some(ch) => Ok(ch),
            None => self.error_at(at, format!("`\\{c}{hex}` is not a Unicode scalar value")),
        }
    }

    fn multiline_basic(&mut self) -> Result<String, ParseError> {
        let open = self.i;
        self.i += 3;
        self.newline();
        let mut out = String::new();
        loop {
            if self.starts_with("\"\"\"") {
                let mut quotes = 0;
                while self.peek() == Some(b'"') && quotes < 5 {
                    quotes += 1;
                    self.i += 1;
                }
                out.extend(std::iter::repeat_n('"', quotes - 3));
                return Ok(out);
            }
            let Some(c) = self.peek_char() else {
                return self.error_at(open, "unterminated multi-line string (missing `\"\"\"`)");
            };
            match c {
                '\\' => {
                    // A line-ending backslash trims the newline and following whitespace.
                    let rest = &self.src[self.i + 1..];
                    let trimmed = rest.trim_start_matches([' ', '\t']);
                    if trimmed.starts_with('\n') || trimmed.starts_with("\r\n") {
                        self.i = self.src.len() - trimmed.len();
                        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n'))
                            || self.starts_with("\r\n")
                        {
                            self.i += 1;
                        }
                    } else {
                        out.push(self.escape()?);
                    }
                }
                '\n' => {
                    out.push('\n');
                    self.i += 1;
                }
                '\r' if self.starts_with("\r\n") => {
                    out.push('\n');
                    self.i += 2;
                }
                c if is_control(c) => {
                    return self.error_at(self.i, "control characters must be escaped in strings");
                }
                c => {
                    out.push(c);
                    self.i += c.len_utf8();
                }
            }
        }
    }

    fn literal_string(&mut self) -> Result<String, ParseError> {
        let open = self.i;
        self.i += 1;
        let start = self.i;
        loop {
            match self.peek_char() {
                Some('\'') => {
                    let s = self.src[start..self.i].to_string();
                    self.i += 1;
                    return Ok(s);
                }
                Some('\n' | '\r') | None => {
                    return self.error_at(open, "unterminated literal string (missing `'`)");
                }
                Some(c) if is_control(c) => {
                    return self.error_at(
                        self.i,
                        "control characters are not allowed in literal strings",
                    );
                }
                Some(c) => self.i += c.len_utf8(),
            }
        }
    }

    fn multiline_literal(&mut self) -> Result<String, ParseError> {
        let open = self.i;
        self.i += 3;
        self.newline();
        let mut out = String::new();
        loop {
            if self.starts_with("'''") {
                let mut quotes = 0;
                while self.peek() == Some(b'\'') && quotes < 5 {
                    quotes += 1;
                    self.i += 1;
                }
                out.extend(std::iter::repeat_n('\'', quotes - 3));
                return Ok(out);
            }
            match self.peek_char() {
                None => {
                    return self.error_at(
                        open,
                        "unterminated multi-line literal string (missing `'''`)",
                    );
                }
                Some('\r') if self.starts_with("\r\n") => {
                    out.push('\n');
                    self.i += 2;
                }
                Some(c) if c != '\n' && is_control(c) => {
                    return self.error_at(
                        self.i,
                        "control characters are not allowed in literal strings",
                    );
                }
                Some(c) => {
                    out.push(c);
                    self.i += c.len_utf8();
                }
            }
        }
    }
}

fn is_control(c: char) -> bool {
    (c < ' ' && c != '\t') || c == '\x7f'
}

/// Underscores must sit between two digits; at least one digit is required.
fn underscores_ok(s: &str, digit: impl Fn(char) -> bool) -> bool {
    if s.is_empty() {
        return false;
    }
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' {
            let before = i > 0 && digit(chars[i - 1]);
            let after = chars.get(i + 1).is_some_and(|&n| digit(n));
            if !before || !after {
                return false;
            }
        } else if !digit(c) {
            return false;
        }
    }
    true
}

fn join_key(key: &[(String, Pos)]) -> String {
    key.iter()
        .map(|(k, _)| format_key(k))
        .collect::<Vec<_>>()
        .join(".")
}

fn freeze(table: &mut Table) {
    table.kind = TableKind::Inline;
    for e in &mut table.entries {
        if let Value::Table(t) = &mut e.item.value {
            freeze(t);
        }
    }
}

fn redefined(pos: Pos, message: String, first: Pos) -> ParseError {
    ParseError {
        pos,
        message,
        help: Some(format!("it was first defined on line {}", first.line)),
    }
}

/// The table a `key = value` line after header `path` writes into.
fn current_table<'t>(root: &'t mut Table, path: &[String]) -> &'t mut Table {
    let mut table = root;
    for key in path {
        let index = table.index_of(key).expect("header tables exist");
        table = child_table(table, index).expect("header path is made of tables");
    }
    table
}

/// The table at `entries[index]`, or the last table of an array of tables.
fn child_table(table: &mut Table, index: usize) -> Option<&mut Table> {
    match &mut table.entries[index].item.value {
        Value::Table(t) => Some(t),
        Value::Array(a) if a.of_tables => match &mut a.items.last_mut()?.value {
            Value::Table(t) => Some(t),
            _ => None,
        },
        _ => None,
    }
}

fn open_table(root: &mut Table, key: &Key, array: bool, header_pos: Pos) -> Result<(), ParseError> {
    let mut table = root;
    let path = join_key(key);
    for (n, (name, pos)) in key.iter().enumerate() {
        let last = n + 1 == key.len();
        let existing = table.index_of(name);
        if !last {
            let index = match existing {
                Some(i) => {
                    let entry = &table.entries[i];
                    match &entry.item.value {
                        Value::Table(t) if t.kind == TableKind::Inline => {
                            return Err(redefined(
                                *pos,
                                format!("cannot extend the inline table `{name}`"),
                                entry.key_pos,
                            ));
                        }
                        Value::Table(_) => i,
                        Value::Array(a) if a.of_tables => i,
                        other => {
                            return Err(redefined(
                                *pos,
                                format!("`{name}` is already {}, not a table", other.type_name()),
                                entry.key_pos,
                            ));
                        }
                    }
                }
                None => {
                    table.entries.push(Entry {
                        key: name.clone(),
                        key_pos: *pos,
                        item: Item {
                            value: Value::Table(Table {
                                pos: *pos,
                                ..Table::default()
                            }),
                            pos: *pos,
                        },
                    });
                    table.entries.len() - 1
                }
            };
            table = child_table(table, index).expect("checked above");
            continue;
        }
        let fresh = Table {
            pos: header_pos,
            kind: TableKind::Header,
            entries: Vec::new(),
        };
        match existing {
            None => {
                let value = if array {
                    Value::Array(Array {
                        items: vec![Item {
                            value: Value::Table(fresh),
                            pos: header_pos,
                        }],
                        of_tables: true,
                    })
                } else {
                    Value::Table(fresh)
                };
                table.entries.push(Entry {
                    key: name.clone(),
                    key_pos: *pos,
                    item: Item {
                        value,
                        pos: header_pos,
                    },
                });
            }
            Some(i) => {
                let first = table.entries[i].key_pos;
                match (&mut table.entries[i].item.value, array) {
                    (Value::Table(t), false) if t.kind == TableKind::Implicit => {
                        t.kind = TableKind::Header;
                        t.pos = header_pos;
                    }
                    (Value::Table(_), false) => {
                        return Err(redefined(
                            header_pos,
                            format!("table [{path}] is defined more than once"),
                            first,
                        ));
                    }
                    (Value::Array(a), true) if a.of_tables => a.items.push(Item {
                        value: Value::Table(fresh),
                        pos: header_pos,
                    }),
                    (Value::Array(a), false) if a.of_tables => {
                        return Err(redefined(
                            header_pos,
                            format!("[{path}] is an array of tables; use [[{path}]] to add to it"),
                            first,
                        ));
                    }
                    (other, _) => {
                        return Err(redefined(
                            header_pos,
                            format!("`{path}` is already {}", other.type_name()),
                            first,
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn insert_dotted(table: &mut Table, key: &Key, item: Item) -> Result<(), ParseError> {
    let (last, prefix) = key.split_last().expect("keys are never empty");
    let mut table = table;
    for (name, pos) in prefix {
        let index = match table.index_of(name) {
            Some(i) => {
                let first = table.entries[i].key_pos;
                match &mut table.entries[i].item.value {
                    Value::Table(t)
                        if matches!(t.kind, TableKind::Dotted | TableKind::Implicit) =>
                    {
                        t.kind = TableKind::Dotted;
                    }
                    Value::Table(t) if t.kind == TableKind::Inline => {
                        return Err(redefined(
                            *pos,
                            format!("cannot extend the inline table `{name}`"),
                            first,
                        ));
                    }
                    Value::Table(_) => {
                        return Err(redefined(
                            *pos,
                            format!(
                                "cannot add to table `{name}` with a dotted key; it has its own [header]"
                            ),
                            first,
                        ));
                    }
                    other => {
                        return Err(redefined(
                            *pos,
                            format!("`{name}` is already {}", other.type_name()),
                            first,
                        ));
                    }
                }
                i
            }
            None => {
                table.entries.push(Entry {
                    key: name.clone(),
                    key_pos: *pos,
                    item: Item {
                        value: Value::Table(Table {
                            pos: *pos,
                            kind: TableKind::Dotted,
                            entries: Vec::new(),
                        }),
                        pos: *pos,
                    },
                });
                table.entries.len() - 1
            }
        };
        table = match &mut table.entries[index].item.value {
            Value::Table(t) => t,
            _ => unreachable!("checked above"),
        };
    }
    let (name, pos) = last;
    if let Some(i) = table.index_of(name) {
        return Err(redefined(
            *pos,
            format!("duplicate key `{name}`"),
            table.entries[i].key_pos,
        ));
    }
    table.entries.push(Entry {
        key: name.clone(),
        key_pos: *pos,
        item,
    });
    Ok(())
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// A basic (double-quoted) TOML string with the necessary escapes.
pub fn format_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if is_control(c) => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A key, bare when possible and quoted otherwise.
pub fn format_key(key: &str) -> String {
    if !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        key.to_string()
    } else {
        format_string(key)
    }
}

/// A value in inline form (`"x"`, `[1, 2]`, `{ a = 1 }`).
pub fn format_value(value: &Value) -> String {
    match value {
        Value::String(s) => format_string(s),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) => {
            if f.is_nan() {
                "nan".into()
            } else if f.is_infinite() {
                if *f > 0.0 {
                    "inf".into()
                } else {
                    "-inf".into()
                }
            } else {
                let s = format!("{f:?}");
                if s.contains(['.', 'e', 'E']) {
                    s
                } else {
                    format!("{s}.0")
                }
            }
        }
        Value::Boolean(b) => b.to_string(),
        Value::Array(a) => {
            let items: Vec<String> = a.items.iter().map(|i| format_value(&i.value)).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Table(t) => {
            if t.entries.is_empty() {
                return "{}".into();
            }
            let items: Vec<String> = t
                .entries
                .iter()
                .map(|e| format!("{} = {}", format_key(&e.key), format_value(&e.item.value)))
                .collect();
            format!("{{ {} }}", items.join(", "))
        }
    }
}

/// Writes a table as a TOML document: plain entries first, then `[tables]`
/// and `[[arrays of tables]]`, each in insertion order.
pub fn to_string(table: &Table) -> String {
    let mut out = String::new();
    write_table(&mut out, table, &mut Vec::new());
    out
}

fn is_section(value: &Value) -> bool {
    match value {
        Value::Table(t) => t.kind != TableKind::Inline,
        Value::Array(a) => a.of_tables,
        _ => false,
    }
}

fn write_table(out: &mut String, table: &Table, path: &mut Vec<String>) {
    for e in &table.entries {
        if !is_section(&e.item.value) {
            out.push_str(&format!(
                "{} = {}\n",
                format_key(&e.key),
                format_value(&e.item.value)
            ));
        }
    }
    for e in &table.entries {
        path.push(format_key(&e.key));
        match &e.item.value {
            Value::Table(t) if t.kind != TableKind::Inline => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&format!("[{}]\n", path.join(".")));
                write_table(out, t, path);
            }
            Value::Array(a) if a.of_tables => {
                for item in &a.items {
                    if let Value::Table(t) = &item.value {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&format!("[[{}]]\n", path.join(".")));
                        write_table(out, t, path);
                    }
                }
            }
            _ => {}
        }
        path.pop();
    }
}

// ---------------------------------------------------------------------------
// Minimal editing
// ---------------------------------------------------------------------------

fn starts_with_path(path: &[String], prefix: &[String]) -> bool {
    path.len() >= prefix.len() && path[..prefix.len()] == *prefix
}

fn full_path(s: &Statement) -> Vec<String> {
    let mut p = s.table.clone();
    p.extend(s.key.iter().cloned());
    p
}

fn check_not_inline(doc: &Document, table: &[String]) -> Result<(), ParseError> {
    for s in &doc.statements {
        if s.kind != StatementKind::KeyValue {
            continue;
        }
        let full = full_path(s);
        if full.len() <= table.len() && table[..full.len()] == *full {
            return Err(ParseError {
                pos: Pos::default(),
                message: format!(
                    "[{}] is written as an inline value and cannot be edited automatically",
                    table.join(".")
                ),
                help: Some("edit vanta.toml by hand".into()),
            });
        }
    }
    Ok(())
}

/// The byte ranges of every statement that defines `table.key` (a line, a
/// dotted line such as `key.version = ...`, or a `[table.key]` section).
fn entry_spans(doc: &Document, text: &str, target: &[String]) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    for (n, s) in doc.statements.iter().enumerate() {
        match s.kind {
            StatementKind::KeyValue => {
                if starts_with_path(&full_path(s), target) {
                    spans.push(s.span.clone());
                }
            }
            StatementKind::Table | StatementKind::ArrayTable => {
                if starts_with_path(&s.table, target) {
                    let end = doc.statements[n + 1..]
                        .iter()
                        .find(|t| t.kind != StatementKind::KeyValue)
                        .map_or(text.len(), |t| t.span.start);
                    spans.push(s.span.start..end);
                }
            }
        }
    }
    spans.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in spans {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

fn owned(path: &[&str]) -> Vec<String> {
    path.iter().map(|s| s.to_string()).collect()
}

/// Removes `key` from `[table]`, keeping everything else byte for byte.
/// Returns `Ok(None)` when the key is not there.
pub fn remove_entry(text: &str, table: &[&str], key: &str) -> Result<Option<String>, ParseError> {
    let doc = parse(text)?;
    let table = owned(table);
    check_not_inline(&doc, &table)?;
    let mut target = table.clone();
    target.push(key.to_string());
    let spans = entry_spans(&doc, text, &target);
    if spans.is_empty() {
        return Ok(None);
    }
    let mut out = text.to_string();
    for r in spans.iter().rev() {
        out.replace_range(r.clone(), "");
    }
    parse(&out)?;
    Ok(Some(out))
}

/// Sets `key = value` in `[table]` (`value` is already TOML text, such as
/// `{ version = "0.1.0" }`). An existing line for the key is replaced in
/// place; a new one goes after the table's last entry, and a missing table is
/// appended at the end of the document.
pub fn upsert_entry(
    text: &str,
    table: &[&str],
    key: &str,
    value: &str,
) -> Result<String, ParseError> {
    let doc = parse(text)?;
    let table_path = owned(table);
    check_not_inline(&doc, &table_path)?;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let line = format!("{} = {}", format_key(key), value);
    let mut target = table_path.clone();
    target.push(key.to_string());
    let spans = entry_spans(&doc, text, &target);
    let exact = doc.statements.iter().find(|s| {
        s.kind == StatementKind::KeyValue && s.table == table_path && s.key == [key.to_string()]
    });
    if let (Some(exact), 1) = (exact, spans.len())
        && spans[0] == exact.span
    {
        let old = &text[exact.span.clone()];
        let indent: String = old
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let ending = if old.ends_with("\r\n") {
            "\r\n"
        } else if old.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let mut out = text.to_string();
        out.replace_range(exact.span.clone(), &format!("{indent}{line}{ending}"));
        parse(&out)?;
        return Ok(out);
    }
    let base = if spans.is_empty() {
        text.to_string()
    } else {
        let mut out = text.to_string();
        for r in spans.iter().rev() {
            out.replace_range(r.clone(), "");
        }
        out
    };
    let doc = parse(&base)?;
    let header = doc
        .statements
        .iter()
        .position(|s| s.kind == StatementKind::Table && s.table == table_path);
    let mut out = base.clone();
    match header {
        Some(h) => {
            let mut insert_at = doc.statements[h].span.end;
            let mut indent = String::new();
            for s in &doc.statements[h + 1..] {
                if s.kind != StatementKind::KeyValue {
                    break;
                }
                insert_at = s.span.end;
                indent = base[s.span.clone()]
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .collect();
            }
            let mut insertion = String::new();
            if insert_at == base.len() && !base.is_empty() && !base.ends_with('\n') {
                insertion.push_str(newline);
            }
            insertion.push_str(&format!("{indent}{line}{newline}"));
            out.insert_str(insert_at, &insertion);
        }
        None => {
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push_str(newline);
                }
                if !out.ends_with(&format!("{newline}{newline}")) {
                    out.push_str(newline);
                }
            }
            let header: Vec<String> = table_path.iter().map(|k| format_key(k)).collect();
            out.push_str(&format!("[{}]{newline}{line}{newline}", header.join(".")));
        }
    }
    parse(&out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(t: &'a Table, path: &str) -> &'a Item {
        let mut table = t;
        let parts: Vec<&str> = path.split('.').collect();
        for (i, p) in parts.iter().enumerate() {
            let item = table.get(p).unwrap_or_else(|| panic!("missing {path}"));
            if i + 1 == parts.len() {
                return item;
            }
            table = item.as_table().expect("table");
        }
        unreachable!()
    }

    #[test]
    fn scalars_and_comments() {
        let doc = parse(
            "# comment\nname = \"vanta\" # trailing\nint = -1_000\nhex = 0xff\noct = 0o17\nbin = 0b101\n\
             f = 6.25e-1\nyes = true\nno = false\nlit = 'C:\\path'\ninf = -inf\n",
        )
        .unwrap();
        let r = &doc.root;
        assert_eq!(get(r, "name").as_str(), Some("vanta"));
        assert_eq!(get(r, "int").as_integer(), Some(-1000));
        assert_eq!(get(r, "hex").as_integer(), Some(255));
        assert_eq!(get(r, "oct").as_integer(), Some(15));
        assert_eq!(get(r, "bin").as_integer(), Some(5));
        assert_eq!(get(r, "f").value, Value::Float(0.625));
        assert_eq!(get(r, "yes").as_bool(), Some(true));
        assert_eq!(get(r, "no").as_bool(), Some(false));
        assert_eq!(get(r, "lit").as_str(), Some("C:\\path"));
        assert_eq!(get(r, "inf").value, Value::Float(f64::NEG_INFINITY));
        assert_eq!(get(r, "int").pos, Pos { line: 3, column: 7 });
    }

    #[test]
    fn strings_and_escapes() {
        let doc = parse(
            "a = \"tab\\there \\u00e9 \\U0001F600 \\\"q\\\"\"\n\
             b = \"\"\"\nline one\nline two \\\n    continued\"\"\"\n\
             c = '''\n raw \\n ''' \n\
             d = \"\"\"quote\"\"\"\"\"\n\
             \"quoted key\" = 1\n",
        )
        .unwrap();
        let r = &doc.root;
        assert_eq!(get(r, "a").as_str(), Some("tab\there é 😀 \"q\""));
        assert_eq!(get(r, "b").as_str(), Some("line one\nline two continued"));
        assert_eq!(get(r, "c").as_str(), Some(" raw \\n "));
        assert_eq!(get(r, "d").as_str(), Some("quote\"\""));
        assert_eq!(doc.root.get("quoted key").unwrap().as_integer(), Some(1));
    }

    #[test]
    fn tables_arrays_inline() {
        let doc = parse(
            "[package]\nname = \"x\"\n\n[target.linux]\nlink = [\n  \"pthread\",\n  \"m\", # math\n]\n\
             [[version]]\nversion = \"0.1.0\"\n[[version]]\nversion = \"0.2.0\"\ndeps = { a = \"^1\", b.c = 2 }\n\
             [dotted]\na.b.c = 1\na.b.d = 2\n",
        )
        .unwrap();
        let r = &doc.root;
        assert_eq!(get(r, "package.name").as_str(), Some("x"));
        let link = get(r, "target.linux.link").as_array().unwrap();
        assert_eq!(link.items.len(), 2);
        let versions = r.get("version").unwrap().as_array().unwrap();
        assert!(versions.of_tables);
        assert_eq!(versions.items.len(), 2);
        let second = versions.items[1].as_table().unwrap();
        assert_eq!(get(second, "deps.b.c").as_integer(), Some(2));
        assert_eq!(get(r, "dotted.a.b.d").as_integer(), Some(2));
    }

    #[test]
    fn error_positions() {
        let cases: &[(&str, (usize, usize), &str)] = &[
            ("a = 1\na = 2\n", (2, 1), "duplicate key `a`"),
            ("[x]\n[x]\n", (2, 1), "defined more than once"),
            ("a = \"open\n", (1, 5), "unterminated string"),
            ("a = hello\n", (1, 5), "expected a value"),
            ("a = 1 b = 2\n", (1, 7), "after a value"),
            ("a = [1, 2\n", (1, 5), "unclosed array"),
            ("a = 012\n", (1, 5), "leading zeros"),
            ("a = 1__0\n", (1, 5), "invalid number"),
            ("a = 1979-05-27\n", (1, 5), "dates and times"),
            ("a = \"\\q\"\n", (1, 6), "invalid escape"),
            ("x = { a = 1 }\n[x]\n", (2, 1), "defined more than once"),
            ("x = { a = 1 }\n[x.y]\n", (2, 2), "inline table"),
            ("[a]\nb.c = 1\n[a.b]\n", (3, 1), "defined more than once"),
            ("a = 99999999999999999999\n", (1, 5), "out of range"),
            ("[t\n", (1, 3), "expected `]`"),
            ("é = 1\n", (1, 1), "expected a key"),
            ("v = 1\n[v.x]\n", (2, 2), "already an integer"),
        ];
        for (src, (line, column), message) in cases {
            let err = parse(src).expect_err(src);
            assert_eq!(
                (err.pos.line, err.pos.column),
                (*line, *column),
                "{src:?}: {err}"
            );
            assert!(err.message.contains(message), "{src:?}: {}", err.message);
        }
    }

    #[test]
    fn writer_round_trip() {
        let mut root = Table::new();
        root.insert("version", Value::Integer(1));
        let mut pkg = Table {
            kind: TableKind::Header,
            ..Table::default()
        };
        pkg.insert("name", Value::String("a \"b\"\n".into()));
        pkg.insert(
            "dependencies",
            Value::Array(Array {
                items: vec![Item {
                    value: Value::String("x".into()),
                    pos: Pos::default(),
                }],
                of_tables: false,
            }),
        );
        root.insert(
            "package",
            Value::Array(Array {
                items: vec![Item {
                    value: Value::Table(pkg),
                    pos: Pos::default(),
                }],
                of_tables: true,
            }),
        );
        let text = to_string(&root);
        assert_eq!(
            text,
            "version = 1\n\n[[package]]\nname = \"a \\\"b\\\"\\n\"\ndependencies = [\"x\"]\n"
        );
        let doc = parse(&text).unwrap();
        let pkgs = doc.root.get("package").unwrap().as_array().unwrap();
        let p = pkgs.items[0].as_table().unwrap();
        assert_eq!(p.get("name").unwrap().as_str(), Some("a \"b\"\n"));
    }

    #[test]
    fn edits_preserve_formatting() {
        let text = "# My project\n[package]\nname = \"x\"  # the name\n\n[dependencies]\n# math\nvector = \"0.1.0\"\n\n[profile.release]\nlto = true\n";
        let added =
            upsert_entry(text, &["dependencies"], "local", "{ path = \"../local\" }").unwrap();
        assert_eq!(
            added,
            "# My project\n[package]\nname = \"x\"  # the name\n\n[dependencies]\n# math\nvector = \"0.1.0\"\nlocal = { path = \"../local\" }\n\n[profile.release]\nlto = true\n"
        );
        let replaced = upsert_entry(
            &added,
            &["dependencies"],
            "vector",
            "{ version = \"0.2.0\" }",
        )
        .unwrap();
        assert!(replaced.contains("vector = { version = \"0.2.0\" }\nlocal"));
        let removed = remove_entry(&replaced, &["dependencies"], "vector")
            .unwrap()
            .unwrap();
        assert_eq!(
            removed,
            "# My project\n[package]\nname = \"x\"  # the name\n\n[dependencies]\n# math\nlocal = { path = \"../local\" }\n\n[profile.release]\nlto = true\n"
        );
        assert_eq!(
            remove_entry(&removed, &["dependencies"], "nope").unwrap(),
            None
        );
        let new_table = upsert_entry(
            "[package]\nname = \"x\"",
            &["target", "linux", "dependencies"],
            "a",
            "\"1\"",
        )
        .unwrap();
        assert_eq!(
            new_table,
            "[package]\nname = \"x\"\n\n[target.linux.dependencies]\na = \"1\"\n"
        );
        let section = "[dependencies.foo]\nversion = \"1\"\n\n[build]\n";
        let gone = remove_entry(section, &["dependencies"], "foo")
            .unwrap()
            .unwrap();
        assert_eq!(gone, "[build]\n");
        let crlf = upsert_entry(
            "[dependencies]\r\na = \"1\"\r\n",
            &["dependencies"],
            "b",
            "\"2\"",
        )
        .unwrap();
        assert_eq!(crlf, "[dependencies]\r\na = \"1\"\r\nb = \"2\"\r\n");
        let empty = upsert_entry(
            "[dependencies]\n\n[build]\n",
            &["dependencies"],
            "b",
            "\"2\"",
        )
        .unwrap();
        assert_eq!(empty, "[dependencies]\nb = \"2\"\n\n[build]\n");
        assert!(upsert_entry("dependencies = {}\n", &["dependencies"], "b", "\"2\"").is_err());
    }
}
