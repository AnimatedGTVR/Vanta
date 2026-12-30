//! `vanta fmt`: the source formatter.
//!
//! The formatter works on tokens and comments, so it never loses a comment.
//! It keeps every line break the author wrote (line breaks end statements in
//! Vanta), normalizes indentation to four spaces per block, normalizes the
//! spacing between tokens, keeps at most one blank line in a row, and keeps
//! the presence or absence of whitespace before `[` and `(`, which is
//! meaningful in Vanta (`a[i]` indexes, `a [ ... ]` starts a block).
//!
//! After formatting, the result is lexed again and compared with the input
//! token by token; if anything but whitespace differs, the file is left as it was.

use std::fs;
use std::path::{Path, PathBuf};

use crate::diag::FileId;
use crate::syntax::lexer;
use crate::syntax::token::{Span, Tk, Token};
use crate::term::{Term, Tone};

#[derive(Clone, Copy)]
enum Item {
    Tok(Token),
    Comment(Span),
}

impl Item {
    fn span(&self) -> Span {
        match self {
            Item::Tok(t) => t.span,
            Item::Comment(s) => *s,
        }
    }
}

struct Opener {
    block: bool,
    indent: usize,
}

fn ends_operand(k: Tk) -> bool {
    matches!(
        k,
        Tk::Ident
            | Tk::Int
            | Tk::Float
            | Tk::Str
            | Tk::Char
            | Tk::RParen
            | Tk::RBracket
            | Tk::SelfKw
            | Tk::True
            | Tk::False
            | Tk::None
            | Tk::Null
            | Tk::Question
    )
}

fn is_binary_op(k: Tk) -> bool {
    matches!(
        k,
        Tk::Eq
            | Tk::EqEq
            | Tk::NotEq
            | Tk::Lt
            | Tk::Le
            | Tk::Gt
            | Tk::Ge
            | Tk::Plus
            | Tk::Minus
            | Tk::Star
            | Tk::Slash
            | Tk::Percent
            | Tk::PlusWrap
            | Tk::MinusWrap
            | Tk::StarWrap
            | Tk::Amp
            | Tk::Pipe
            | Tk::Caret
            | Tk::AndAnd
            | Tk::OrOr
            | Tk::Shl
            | Tk::Shr
            | Tk::PlusEq
            | Tk::MinusEq
            | Tk::StarEq
            | Tk::SlashEq
            | Tk::PercentEq
            | Tk::AmpEq
            | Tk::PipeEq
            | Tk::CaretEq
            | Tk::ShlEq
            | Tk::ShrEq
            | Tk::QuestionQuestion
            | Tk::Arrow
            | Tk::FatArrow
            | Tk::Bang
    )
}

/// Formats Vanta source text. Returns an error message if the text cannot be lexed.
pub fn format_source(src: &str) -> Result<String, String> {
    let lexed = lexer::lex(src, FileId(0)).map_err(|d| d.message)?;
    let mut items: Vec<Item> = lexed.tokens.iter().filter(|t| t.kind != Tk::Eof).map(|t| Item::Tok(*t)).collect();
    items.extend(lexed.comments.iter().map(|s| Item::Comment(*s)));
    items.sort_by_key(|i| i.span().start);
    let text = |s: Span| &src[s.start as usize..s.end as usize];
    let newlines_between = |a: u32, b: u32| src[a as usize..b as usize].bytes().filter(|c| *c == b'\n').count();
    let has_space_between = |a: u32, b: u32| src[a as usize..b as usize].bytes().any(|c| c == b' ' || c == b'\t');

    let mut out = String::with_capacity(src.len() + src.len() / 8);
    let mut stack: Vec<Opener> = Vec::new();
    let mut line = String::new();
    let mut line_indent = 0usize;
    let mut prev: Option<Item> = None;
    let mut prev_unary = false;
    let mut continuation = false;
    let mut prev_rule = false;
    for (idx, item) in items.iter().enumerate() {
        let span = item.span();
        let nl = match prev {
            None => 1,
            Some(p) => newlines_between(p.span().end, span.start),
        };
        if nl > 0 {
            if prev.is_some() {
                flush(&mut out, &line, line_indent);
                line.clear();
                if nl > 1 {
                    out.push('\n');
                }
            }
            // Indentation for the new line.
            let blocks = stack.iter().filter(|o| o.block).count();
            let mut indent = stack.last().map_or(0, |o| o.indent + usize::from(o.block));
            let closes = matches!(item, Item::Tok(t) if matches!(t.kind, Tk::RBracket | Tk::RParen));
            if closes {
                indent = stack.last().map_or(0, |o| o.indent);
            } else if let Some(top) = stack.last() {
                if !top.block {
                    // Inside parentheses or a bracket opened mid-line: one level deeper.
                    indent = top.indent + 1;
                }
            }
            let starts_dot = matches!(item, Item::Tok(t) if t.kind == Tk::Dot);
            // Contract clauses sit one level inside the declaration they belong to.
            let contract = matches!(item, Item::Tok(t) if matches!(t.kind, Tk::Require | Tk::Ensure));
            // So do ordered rules: `when cond: value` and `else: value` lines.
            // (A match arm can be `else: value` too; a rule `else` follows a rule `when` line.)
            let rule = match item {
                Item::Tok(t) if t.kind == Tk::When => is_rule_line(&items[idx..], src),
                Item::Tok(t) if t.kind == Tk::Else => prev_rule && is_rule_line(&items[idx..], src),
                Item::Comment(_) => prev_rule,
                _ => false,
            };
            prev_rule = rule;
            if !closes && (continuation || starts_dot || contract || rule) {
                indent += 1;
            }
            let _ = blocks;
            line_indent = indent;
            prev_unary = false;
        }
        match item {
            Item::Comment(s) => {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(text(*s).trim_end());
                continuation = false;
            }
            Item::Tok(t) => {
                let k = t.kind;
                if !line.is_empty() {
                    let p = prev.unwrap();
                    let space = match p {
                        Item::Comment(_) => true,
                        Item::Tok(pt) => space_between(pt.kind, k, prev_unary, has_space_between(pt.span.end, t.span.start)),
                    };
                    if space {
                        line.push(' ');
                    }
                }
                line.push_str(text(t.span));
                // Unary operators bind to what follows.
                prev_unary = matches!(k, Tk::Minus | Tk::Bang | Tk::Tilde)
                    && match prev {
                        Some(Item::Tok(pt)) if nl == 0 => !ends_operand(pt.kind),
                        _ => true,
                    };
                match k {
                    Tk::LBracket | Tk::LParen => {
                        let next_on_new_line = items.get(idx + 1).is_some_and(|n| newlines_between(span.end, n.span().start) > 0);
                        stack.push(Opener { block: next_on_new_line, indent: line_indent });
                    }
                    Tk::RBracket | Tk::RParen => {
                        stack.pop();
                    }
                    _ => {}
                }
                // A line ending in a binary operator continues on the next line.
                continuation = is_binary_op(k) && !prev_unary && k != Tk::Bang;
            }
        }
        prev = Some(*item);
    }
    if !line.is_empty() {
        flush(&mut out, &line, line_indent);
    }
    let result = tidy(&out);
    verify(src, &result)?;
    Ok(result)
}

/// The line starting at `items[0]` (`when` or `else`) is an ordered rule: a `:` comes
/// before any `[` outside parentheses, on the same line.
fn is_rule_line(items: &[Item], src: &str) -> bool {
    let mut depth = 0i32;
    for (i, it) in items.iter().enumerate() {
        if i > 0 && src[items[i - 1].span().end as usize..it.span().start as usize].contains('\n') {
            return false;
        }
        let Item::Tok(t) = it else { continue };
        match t.kind {
            Tk::LParen => depth += 1,
            Tk::RParen => depth -= 1,
            Tk::LBracket if depth == 0 => return false,
            Tk::Colon if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn space_between(a: Tk, b: Tk, a_unary: bool, source_space: bool) -> bool {
    // Adjacency before `[` and `(` is meaningful: keep it exactly.
    if matches!(b, Tk::LBracket | Tk::LParen) {
        return source_space;
    }
    // Inside brackets keep the author's choice of `[ x ]` or `[x]`.
    if a == Tk::LBracket || b == Tk::RBracket {
        return source_space;
    }
    if a == Tk::LParen || b == Tk::RParen {
        return false;
    }
    if a_unary {
        return false;
    }
    match (a, b) {
        (_, Tk::Comma | Tk::Semi | Tk::Colon | Tk::Dot | Tk::Question) => false,
        (Tk::Dot, _) => false,
        (_, Tk::DotDot | Tk::DotDotEq) | (Tk::DotDot | Tk::DotDotEq, _) => false,
        (Tk::At, _) => false,
        (Tk::Comma | Tk::Semi | Tk::Colon, _) => true,
        _ => true,
    }
}

fn flush(out: &mut String, line: &str, indent: usize) {
    if line.trim().is_empty() {
        out.push('\n');
        return;
    }
    for _ in 0..indent {
        out.push_str("    ");
    }
    out.push_str(line.trim_end());
    out.push('\n');
}

/// Removes blank lines at the start, after an opening `[`, before a closing `]`,
/// and repeated blank lines; ends the file with exactly one newline.
fn tidy(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end()).collect();
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if l.is_empty() {
            let prev = out.last().copied();
            let next = lines[i + 1..].iter().find(|x| !x.is_empty()).copied();
            let after_open = prev.is_none_or(|p| p.ends_with('[') || p.ends_with('(') || p.is_empty());
            let before_close = next.is_none_or(|n| n.trim_start().starts_with(']') || n.trim_start().starts_with(')'));
            if after_open || before_close {
                continue;
            }
        }
        out.push(l);
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// The formatted text must lex to the same tokens with the same line breaks and
/// the same adjacency before `[` and `(`.
fn verify(original: &str, formatted: &str) -> Result<(), String> {
    let a = lexer::lex(original, FileId(0)).map_err(|d| d.message)?;
    let b = lexer::lex(formatted, FileId(0)).map_err(|d| format!("formatter produced invalid text: {}", d.message))?;
    if a.tokens.len() != b.tokens.len() || a.comments.len() != b.comments.len() {
        return Err("formatting would change the program; the file was left unchanged (please report this)".into());
    }
    for (x, y) in a.tokens.iter().zip(&b.tokens) {
        let same_text = original[x.span.start as usize..x.span.end as usize] == formatted[y.span.start as usize..y.span.end as usize];
        let same_shape = x.kind == y.kind && x.nl_before() == y.nl_before() && (!matches!(x.kind, Tk::LBracket | Tk::LParen) || x.joined() == y.joined());
        if !same_text || !same_shape {
            return Err("formatting would change the program; the file was left unchanged (please report this)".into());
        }
    }
    Ok(())
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        if path.extension().is_some_and(|e| e == "va") {
            out.push(path.to_path_buf());
        }
        return;
    }
    let Ok(rd) = fs::read_dir(path) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for e in entries {
        let name = e.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with('.') || name == "build" || name == "vendor" || name == "target" {
            continue;
        }
        collect(&e, out);
    }
}

pub fn command(args: &[String], term: &Term) -> i32 {
    let mut check = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            s if s.starts_with('-') => {
                term.error(&format!("unknown option `{s}`"));
                return 2;
            }
            s => paths.push(PathBuf::from(s)),
        }
    }
    if paths.is_empty() {
        match crate::pkg::manifest::Manifest::find(Path::new(".")) {
            Ok(m) => {
                for d in ["src", "tests", "examples"] {
                    paths.push(m.dir.join(d));
                }
            }
            Err(_) => {
                term.error("no files given and no vanta.toml found");
                return 2;
            }
        }
    }
    let mut files = Vec::new();
    for p in &paths {
        if !p.exists() && args.iter().any(|a| Path::new(a) == p.as_path()) {
            term.error(&format!("`{}` does not exist", p.display()));
            return 2;
        }
        collect(p, &mut files);
    }
    let (mut changed, mut failed) = (0usize, 0usize);
    for f in &files {
        let Ok(src) = fs::read_to_string(f) else {
            term.error(&format!("cannot read `{}`", f.display()));
            failed += 1;
            continue;
        };
        match format_source(&src) {
            Ok(formatted) if formatted != src => {
                changed += 1;
                if check {
                    println!("{}", crate::pkg::display_path(f));
                } else if let Err(e) = fs::write(f, formatted) {
                    term.error(&format!("cannot write `{}`: {e}", f.display()));
                    failed += 1;
                } else {
                    term.verbose_status("Formatted", &crate::pkg::display_path(f));
                }
            }
            Ok(_) => {}
            Err(e) => {
                term.error(&format!("{}: {e}", crate::pkg::display_path(f)));
                failed += 1;
            }
        }
    }
    let noun = |n: usize| if n == 1 { "file" } else { "files" };
    if check {
        if changed > 0 {
            term.status(Tone::Warn, "Unformatted", &format!("{changed} of {} {} would change; run `vanta fmt`", files.len(), noun(files.len())));
            return 1;
        }
        term.status(Tone::Good, "Checked", &format!("{} {} already formatted", files.len(), noun(files.len())));
    } else {
        term.status(Tone::Good, "Formatted", &format!("{changed} of {} {}", files.len(), noun(files.len())));
    }
    if failed > 0 { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::format_source;

    #[test]
    fn normalizes_spacing_and_indentation() {
        let src = "func add(a,b:i32)->i32=a+b\nfunc main() [\n  x=add( 1 ,2 )\n      when (x>0) [\n io.print( x )\n]\n]\n";
        let out = format_source(src).unwrap();
        assert_eq!(out, "func add(a, b: i32) -> i32 = a + b\nfunc main() [\n    x = add(1, 2)\n    when (x > 0) [\n        io.print(x)\n    ]\n]\n");
    }

    #[test]
    fn keeps_bracket_adjacency_and_comments() {
        let src = "func f() [ // entry\n    a = items[0]   // first\n    b = [1,2]\n    when (!a) [ return ]\n]\n";
        let out = format_source(src).unwrap();
        assert_eq!(out, "func f() [ // entry\n    a = items[0] // first\n    b = [1, 2]\n    when (!a) [ return ]\n]\n");
    }

    #[test]
    fn idempotent_and_collapses_blank_lines() {
        let src = "func f() [\n\n\n    x = 1\n\n\n\n    y = -x\n\n]\n";
        let once = format_source(src).unwrap();
        assert_eq!(once, "func f() [\n    x = 1\n\n    y = -x\n]\n");
        assert_eq!(format_source(&once).unwrap(), once);
    }

    #[test]
    fn rules_are_indented() {
        let src = "func sign(n: i32) -> i32\nwhen n > 0: 1\n      when n < 0: -1\nelse: 0\n";
        assert_eq!(format_source(src).unwrap(), "func sign(n: i32) -> i32\n    when n > 0: 1\n    when n < 0: -1\n    else: 0\n");
    }

    #[test]
    fn contracts_are_indented() {
        let src = "func divide(a, b: f64) -> f64\nrequire b != 0\n[\n    return a / b\n]\n";
        assert_eq!(format_source(src).unwrap(), "func divide(a, b: f64) -> f64\n    require b != 0\n[\n    return a / b\n]\n");
    }

    #[test]
    fn error_types_and_ranges() {
        let src = "func f(n:i32)->i32!E [\n    each i in 0 .. n [ ]\n    x = a ?? b\n]\n";
        let out = format_source(src).unwrap();
        assert_eq!(out, "func f(n: i32) -> i32 ! E [\n    each i in 0..n [ ]\n    x = a ?? b\n]\n");
    }
}
