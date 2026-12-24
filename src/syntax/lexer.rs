//! The lexer: one pass over bytes, no backtracking, no allocation per token.
//!
//! Newlines are not tokens; each token records whether a line break or other
//! whitespace precedes it (`NL_BEFORE`, `SPACE_BEFORE`). The parser uses these
//! flags to end statements and to tell `xs[0]` (joined) from `xs [` (a block).

use super::token::{NL_BEFORE, SPACE_BEFORE, Span, Tk, Token};
use crate::diag::{Diagnostic, FileId};

/// Hard limit that keeps hostile input from exhausting memory: 64 MiB of source.
pub const MAX_SOURCE_BYTES: usize = 64 << 20;

pub struct Lexed {
    pub tokens: Vec<Token>,
    /// Comments as spans (`//`, `/* */`), kept for the formatter.
    pub comments: Vec<Span>,
}

pub fn lex(source: &str, file: FileId) -> Result<Lexed, Diagnostic> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(Diagnostic::error(
            "V0100",
            format!(
                "source file is too large ({} bytes, limit {MAX_SOURCE_BYTES})",
                source.len()
            ),
        ));
    }
    let mut lexer = Lexer {
        src: source.as_bytes(),
        text: source,
        pos: 0,
        file,
        tokens: Vec::with_capacity(source.len() / 4 + 16),
        comments: Vec::new(),
    };
    lexer.run()?;
    Ok(Lexed {
        tokens: lexer.tokens,
        comments: lexer.comments,
    })
}

struct Lexer<'a> {
    src: &'a [u8],
    text: &'a str,
    pos: usize,
    file: FileId,
    tokens: Vec<Token>,
    comments: Vec<Span>,
}

impl Lexer<'_> {
    fn error(&self, start: usize, end: usize, message: impl Into<String>, label: &str) -> Diagnostic {
        Diagnostic::error("V0101", message).at(self.file, Span::new(start, end), label)
    }

    fn peek(&self, offset: usize) -> u8 {
        *self.src.get(self.pos + offset).unwrap_or(&0)
    }

    fn run(&mut self) -> Result<(), Diagnostic> {
        let mut flags = NL_BEFORE;
        if self.src.starts_with(b"\xEF\xBB\xBF") {
            self.pos = 3;
        }
        if self.src[self.pos..].starts_with(b"#!") {
            while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                self.pos += 1;
            }
        }
        loop {
            // Whitespace and comments.
            loop {
                match self.peek(0) {
                    b' ' | b'\t' | b'\r' => {
                        self.pos += 1;
                        flags |= SPACE_BEFORE;
                    }
                    b'\n' => {
                        self.pos += 1;
                        flags |= NL_BEFORE | SPACE_BEFORE;
                    }
                    b'/' if self.peek(1) == b'/' && !(self.peek(2) == b'/' && self.peek(3) != b'/') => {
                        let start = self.pos;
                        while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                            self.pos += 1;
                        }
                        self.comments.push(Span::new(start, self.pos));
                        flags |= SPACE_BEFORE;
                    }
                    b'/' if self.peek(1) == b'*' => {
                        let start = self.pos;
                        self.pos += 2;
                        let mut depth = 1;
                        while depth > 0 {
                            if self.pos >= self.src.len() {
                                return Err(self.error(
                                    start,
                                    start + 2,
                                    "unterminated block comment",
                                    "comment starts here",
                                ));
                            }
                            if self.peek(0) == b'/' && self.peek(1) == b'*' {
                                depth += 1;
                                self.pos += 2;
                            } else if self.peek(0) == b'*' && self.peek(1) == b'/' {
                                depth -= 1;
                                self.pos += 2;
                            } else {
                                if self.peek(0) == b'\n' {
                                    flags |= NL_BEFORE;
                                }
                                self.pos += 1;
                            }
                        }
                        self.comments.push(Span::new(start, self.pos));
                        flags |= SPACE_BEFORE;
                    }
                    _ => break,
                }
            }
            let start = self.pos;
            if start >= self.src.len() {
                self.tokens.push(Token {
                    kind: Tk::Eof,
                    flags: flags | NL_BEFORE,
                    span: Span::new(start, start),
                });
                return Ok(());
            }
            let kind = self.token()?;
            self.tokens.push(Token {
                kind,
                flags,
                span: Span::new(start, self.pos),
            });
            flags = 0;
        }
    }

    fn token(&mut self) -> Result<Tk, Diagnostic> {
        let start = self.pos;
        let c = self.peek(0);
        if c == b'_' || c.is_ascii_alphabetic() {
            while matches!(self.peek(0), b'_' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9') {
                self.pos += 1;
            }
            let text = &self.text[start..self.pos];
            return Ok(Tk::keyword(text).unwrap_or(Tk::Ident));
        }
        if c.is_ascii_digit() {
            return self.number();
        }
        if c >= 0x80 {
            let ch = self.text[start..].chars().next().unwrap_or('\u{FFFD}');
            return Err(self.error(
                start,
                start + ch.len_utf8(),
                format!("unexpected character `{ch}` (U+{:04X})", ch as u32),
                "identifiers use ASCII letters, digits and `_`",
            ));
        }
        self.pos += 1;
        let two = |l: &mut Self, next: u8, yes: Tk, no: Tk| {
            if l.peek(0) == next {
                l.pos += 1;
                yes
            } else {
                no
            }
        };
        Ok(match c {
            b'(' => Tk::LParen,
            b')' => Tk::RParen,
            b'[' => Tk::LBracket,
            b']' => Tk::RBracket,
            b',' => Tk::Comma,
            b':' => Tk::Colon,
            b';' => Tk::Semi,
            b'@' => Tk::At,
            b'~' => Tk::Tilde,
            b'.' => {
                if self.peek(0) == b'.' {
                    self.pos += 1;
                    two(self, b'=', Tk::DotDotEq, Tk::DotDot)
                } else {
                    Tk::Dot
                }
            }
            b'-' => match self.peek(0) {
                b'>' => {
                    self.pos += 1;
                    Tk::Arrow
                }
                b'=' => {
                    self.pos += 1;
                    Tk::MinusEq
                }
                b'%' => {
                    self.pos += 1;
                    Tk::MinusWrap
                }
                _ => Tk::Minus,
            },
            b'+' => match self.peek(0) {
                b'=' => {
                    self.pos += 1;
                    Tk::PlusEq
                }
                b'%' => {
                    self.pos += 1;
                    Tk::PlusWrap
                }
                _ => Tk::Plus,
            },
            b'*' => match self.peek(0) {
                b'=' => {
                    self.pos += 1;
                    Tk::StarEq
                }
                b'%' => {
                    self.pos += 1;
                    Tk::StarWrap
                }
                _ => Tk::Star,
            },
            b'/' => {
                if self.peek(0) == b'/' {
                    // Doc comment `/// text`.
                    while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                        self.pos += 1;
                    }
                    Tk::DocComment
                } else {
                    two(self, b'=', Tk::SlashEq, Tk::Slash)
                }
            }
            b'%' => two(self, b'=', Tk::PercentEq, Tk::Percent),
            b'^' => two(self, b'=', Tk::CaretEq, Tk::Caret),
            b'=' => match self.peek(0) {
                b'=' => {
                    self.pos += 1;
                    Tk::EqEq
                }
                b'>' => {
                    self.pos += 1;
                    Tk::FatArrow
                }
                _ => Tk::Eq,
            },
            b'!' => two(self, b'=', Tk::NotEq, Tk::Bang),
            b'<' => match self.peek(0) {
                b'=' => {
                    self.pos += 1;
                    Tk::Le
                }
                b'<' => {
                    self.pos += 1;
                    two(self, b'=', Tk::ShlEq, Tk::Shl)
                }
                _ => Tk::Lt,
            },
            b'>' => match self.peek(0) {
                b'=' => {
                    self.pos += 1;
                    Tk::Ge
                }
                b'>' => {
                    self.pos += 1;
                    two(self, b'=', Tk::ShrEq, Tk::Shr)
                }
                _ => Tk::Gt,
            },
            b'&' => match self.peek(0) {
                b'&' => {
                    self.pos += 1;
                    Tk::AndAnd
                }
                b'=' => {
                    self.pos += 1;
                    Tk::AmpEq
                }
                _ => Tk::Amp,
            },
            b'|' => match self.peek(0) {
                b'|' => {
                    self.pos += 1;
                    Tk::OrOr
                }
                b'=' => {
                    self.pos += 1;
                    Tk::PipeEq
                }
                _ => Tk::Pipe,
            },
            b'?' => two(self, b'?', Tk::QuestionQuestion, Tk::Question),
            b'"' => {
                self.string(start)?;
                Tk::Str
            }
            b'\'' => {
                self.char_literal(start)?;
                Tk::Char
            }
            other => {
                let shown = if other.is_ascii_graphic() {
                    format!("`{}`", other as char)
                } else {
                    format!("byte 0x{other:02X}")
                };
                return Err(self.error(
                    start,
                    start + 1,
                    format!("unexpected character {shown}"),
                    "not valid here",
                ));
            }
        })
    }

    fn number(&mut self) -> Result<Tk, Diagnostic> {
        let start = self.pos;
        if self.peek(0) == b'0' && matches!(self.peek(1), b'x' | b'b' | b'o') {
            let radix = self.peek(1);
            self.pos += 2;
            let digits_start = self.pos;
            while self.peek(0).is_ascii_alphanumeric() || self.peek(0) == b'_' {
                let d = self.peek(0);
                let ok = match radix {
                    b'x' => d.is_ascii_hexdigit() || d == b'_',
                    b'b' => matches!(d, b'0' | b'1' | b'_'),
                    _ => matches!(d, b'0'..=b'7' | b'_'),
                };
                if !ok {
                    return Err(self.error(
                        self.pos,
                        self.pos + 1,
                        format!("invalid digit `{}` in number literal", d as char),
                        "not a digit of this base",
                    ));
                }
                self.pos += 1;
            }
            if self.pos == digits_start {
                return Err(self.error(start, self.pos, "number literal has no digits", "add digits after the prefix"));
            }
            return Ok(Tk::Int);
        }
        while self.peek(0).is_ascii_digit() || self.peek(0) == b'_' {
            self.pos += 1;
        }
        let mut float = false;
        if self.peek(0) == b'.' && self.peek(1).is_ascii_digit() {
            float = true;
            self.pos += 1;
            while self.peek(0).is_ascii_digit() || self.peek(0) == b'_' {
                self.pos += 1;
            }
        }
        if matches!(self.peek(0), b'e' | b'E')
            && (self.peek(1).is_ascii_digit()
                || (matches!(self.peek(1), b'+' | b'-') && self.peek(2).is_ascii_digit()))
        {
            float = true;
            self.pos += 2;
            while self.peek(0).is_ascii_digit() {
                self.pos += 1;
            }
        }
        if self.peek(0).is_ascii_alphabetic() || self.peek(0) == b'_' {
            return Err(self.error(
                self.pos,
                self.pos + 1,
                "unexpected letter after number literal",
                "literals take their type from context; use `as` to convert",
            ));
        }
        Ok(if float { Tk::Float } else { Tk::Int })
    }

    fn escape(&mut self) -> Result<(), Diagnostic> {
        let at = self.pos;
        match self.peek(0) {
            b'n' | b't' | b'r' | b'0' | b'\\' | b'"' | b'\'' | b'{' | b'}' => {
                self.pos += 1;
                Ok(())
            }
            b'x' => {
                if self.peek(1).is_ascii_hexdigit() && self.peek(2).is_ascii_hexdigit() {
                    self.pos += 3;
                    Ok(())
                } else {
                    Err(self.error(at - 1, at + 1, "invalid `\\x` escape", "expected two hex digits, as in `\\x7F`"))
                }
            }
            b'u' if self.peek(1) == b'{' => {
                self.pos += 2;
                let digits = self.pos;
                while self.peek(0).is_ascii_hexdigit() {
                    self.pos += 1;
                }
                let n = self.pos - digits;
                if self.peek(0) != b'}' || n == 0 || n > 6 {
                    return Err(self.error(at - 1, self.pos, "invalid `\\u{...}` escape", "expected 1 to 6 hex digits"));
                }
                let value = u32::from_str_radix(&self.text[digits..self.pos], 16).unwrap_or(u32::MAX);
                self.pos += 1;
                if char::from_u32(value).is_none() {
                    return Err(self.error(at - 1, self.pos, "escape is not a Unicode scalar value", "surrogates and values above U+10FFFF are not characters"));
                }
                Ok(())
            }
            _ => Err(self.error(
                at - 1,
                (at + 1).min(self.src.len()),
                "unknown escape sequence",
                "valid escapes: \\n \\t \\r \\0 \\\\ \\\" \\' \\xHH \\u{H..}",
            )),
        }
    }

    fn string(&mut self, start: usize) -> Result<(), Diagnostic> {
        loop {
            match self.peek(0) {
                0 if self.pos >= self.src.len() => {
                    return Err(self.error(start, start + 1, "unterminated string literal", "string starts here"));
                }
                b'"' => {
                    self.pos += 1;
                    return Ok(());
                }
                b'\\' => {
                    self.pos += 1;
                    self.escape()?;
                }
                b'\n' => {
                    // Multi-line strings are allowed; the newline is part of the value.
                    self.pos += 1;
                }
                _ => self.pos += 1,
            }
        }
    }

    fn char_literal(&mut self, start: usize) -> Result<(), Diagnostic> {
        if self.peek(0) == b'\\' {
            self.pos += 1;
            self.escape()?;
        } else if self.peek(0) == b'\'' || self.peek(0) == b'\n' || self.pos >= self.src.len() {
            return Err(self.error(start, self.pos.max(start + 1), "empty character literal", "write a character between the quotes"));
        } else {
            let ch = self.text[self.pos..].chars().next().unwrap_or('\0');
            self.pos += ch.len_utf8();
        }
        if self.peek(0) != b'\'' {
            return Err(self.error(start, self.pos, "unterminated character literal", "a character literal holds exactly one character"));
        }
        self.pos += 1;
        Ok(())
    }
}

/// Decodes the escapes of a validated string or character literal body.
pub fn unescape(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                let value = u8::from_str_radix(&hex, 16).unwrap_or(0);
                // \xHH above 0x7F would not be valid UTF-8 on its own; store the scalar.
                out.push(value as char);
            }
            Some('u') => {
                chars.next();
                let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.push(c);
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Decodes the escapes of a string literal into raw bytes (`\xHH` is one byte).
pub fn unescape_bytes(body: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut chars = body.chars();
    let mut buf = [0u8; 4];
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('n') => out.push(b'\n'),
            Some('t') => out.push(b'\t'),
            Some('r') => out.push(b'\r'),
            Some('0') => out.push(0),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                out.push(u8::from_str_radix(&hex, 16).unwrap_or(0));
            }
            Some('u') => {
                chars.next();
                let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
                if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
            }
            Some(other) => out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes()),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<Tk> {
        lex(src, FileId(0)).unwrap().tokens.iter().map(|t| t.kind).collect()
    }

    #[test]
    fn keywords_and_punctuation() {
        assert_eq!(
            kinds("func add(a, b: i32) -> i32 = a + b"),
            vec![
                Tk::Func, Tk::Ident, Tk::LParen, Tk::Ident, Tk::Comma, Tk::Ident, Tk::Colon,
                Tk::Ident, Tk::RParen, Tk::Arrow, Tk::Ident, Tk::Eq, Tk::Ident, Tk::Plus,
                Tk::Ident, Tk::Eof
            ]
        );
        assert_eq!(kinds("a +% b ?? c ..= d"), vec![Tk::Ident, Tk::PlusWrap, Tk::Ident, Tk::QuestionQuestion, Tk::Ident, Tk::DotDotEq, Tk::Ident, Tk::Eof]);
    }

    #[test]
    fn joined_brackets() {
        let lexed = lex("xs[0] xs [", FileId(0)).unwrap();
        assert!(lexed.tokens[1].joined());
        assert!(!lexed.tokens[5].joined());
    }

    #[test]
    fn newline_flags_and_comments() {
        let lexed = lex("a // note\nb /* x\n y */ c", FileId(0)).unwrap();
        assert!(lexed.tokens[1].nl_before());
        assert!(lexed.tokens[2].nl_before());
        assert_eq!(lexed.comments.len(), 2);
    }

    #[test]
    fn numbers() {
        assert_eq!(kinds("1_000 0xFF 0b1010 1.5 2e10 3.0e-2"), vec![Tk::Int, Tk::Int, Tk::Int, Tk::Float, Tk::Float, Tk::Float, Tk::Eof]);
        assert!(lex("12abc", FileId(0)).is_err());
        assert!(lex("0x", FileId(0)).is_err());
        assert!(lex("0b102", FileId(0)).is_err());
    }

    #[test]
    fn strings_and_errors() {
        assert_eq!(kinds(r#""a\n\"b" 'c' '\n'"#), vec![Tk::Str, Tk::Char, Tk::Char, Tk::Eof]);
        assert!(lex("\"open", FileId(0)).is_err());
        assert!(lex(r#""\q""#, FileId(0)).is_err());
        assert!(lex("''", FileId(0)).is_err());
        assert!(lex("/* never closed", FileId(0)).is_err());
        assert!(lex("a € b", FileId(0)).is_err());
        assert_eq!(unescape(r"a\tb\u{41}"), "a\tbA");
    }

    #[test]
    fn doc_comments_are_tokens() {
        assert_eq!(kinds("/// docs\nfunc"), vec![Tk::DocComment, Tk::Func, Tk::Eof]);
        assert_eq!(kinds("//// banner\nfunc"), vec![Tk::Func, Tk::Eof]);
    }
}
