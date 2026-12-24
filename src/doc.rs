//! `vanta doc`: static HTML documentation from `///` comments.
//!
//! Public items of every module are listed with their signatures exactly as
//! written in the source and their documentation comments. The output is plain
//! HTML and CSS with no scripts, so it can be served from anywhere or opened
//! from disk.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::diag::FileId;
use crate::syntax::ast::{Body, Func, ItemKind, MemberKind, Vis};
use crate::syntax::token::Span;
use crate::syntax::{lexer, parser};
use crate::term::{Term, Tone};

struct Entry {
    kind: &'static str,
    name: String,
    signature: String,
    doc: String,
    members: Vec<(String, String)>,
}

struct ModuleDoc {
    name: String,
    doc: String,
    entries: Vec<Entry>,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A small subset of Markdown: paragraphs, `code`, fenced code blocks and `- ` lists.
fn render_doc(doc: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    let mut in_list = false;
    let mut para: Vec<String> = Vec::new();
    let inline = |t: &str| -> String {
        let mut r = String::new();
        for (i, part) in t.split('`').enumerate() {
            if i % 2 == 1 {
                let _ = write!(r, "<code>{}</code>", escape(part));
            } else {
                r.push_str(&escape(part));
            }
        }
        r
    };
    let flush_para = |para: &mut Vec<String>, out: &mut String| {
        if !para.is_empty() {
            let _ = writeln!(out, "<p>{}</p>", para.join(" "));
            para.clear();
        }
    };
    for raw in doc.lines() {
        let line = raw.strip_prefix(' ').unwrap_or(raw);
        if line.trim_start().starts_with("```") {
            flush_para(&mut para, &mut out);
            if in_code {
                out.push_str("</code></pre>\n");
            } else {
                out.push_str("<pre><code>");
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&escape(line));
            out.push('\n');
            continue;
        }
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            flush_para(&mut para, &mut out);
            if !in_list {
                out.push_str("<ul>\n");
                in_list = true;
            }
            let _ = writeln!(out, "<li>{}</li>", inline(item));
            continue;
        }
        if in_list {
            out.push_str("</ul>\n");
            in_list = false;
        }
        if line.trim().is_empty() {
            flush_para(&mut para, &mut out);
        } else {
            para.push(inline(line.trim()));
        }
    }
    if in_code {
        out.push_str("</code></pre>\n");
    }
    if in_list {
        out.push_str("</ul>\n");
    }
    flush_para(&mut para, &mut out);
    out
}

fn summary(doc: &str) -> String {
    doc.split("\n\n").next().unwrap_or("").lines().map(str::trim).collect::<Vec<_>>().join(" ")
}

fn slice(src: &str, a: u32, b: u32) -> String {
    let s = &src[a as usize..(b as usize).min(src.len())];
    // Collapse whitespace runs so signatures read on one line.
    let mut out = String::new();
    let mut prev_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

fn func_signature(src: &str, start: u32, f: &Func) -> String {
    let end = match &f.body {
        Some(Body::Block(b)) => b.span.start,
        Some(Body::Expr(e)) => e.span.start,
        None => f.span.end,
    };
    let s = slice(src, start, end);
    s.trim_end_matches('=').trim_end().to_string()
}

fn header_before_members(src: &str, span: Span, first_member: Option<Span>) -> String {
    let end = first_member.map_or(span.end, |m| m.start);
    let s = slice(src, span.start, end);
    let s = s.trim_end_matches(']').trim_end().trim_end_matches('[').trim_end();
    s.to_string()
}

fn document_file(src: &str, name_hint: &str) -> Option<ModuleDoc> {
    let lexed = lexer::lex(src, FileId(0)).ok()?;
    let (file, _) = parser::parse(src, &lexed, FileId(0));
    let name = file.module.as_ref().map(|(p, _)| p.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".")).unwrap_or_else(|| name_hint.to_string());
    let mut entries = Vec::new();
    for item in &file.items {
        if item.vis != Vis::Public {
            continue;
        }
        let doc = item.doc.clone().unwrap_or_default();
        let entry = match &item.kind {
            ItemKind::Func(f) => {
                Entry { kind: "func", name: f.name.name.clone(), signature: func_signature(src, item.span.start, f), doc, members: Vec::new() }
            }
            ItemKind::Type(t) => {
                let mut members = Vec::new();
                for m in &t.members {
                    if m.vis != Vis::Public && !matches!(m.kind, MemberKind::Init(_)) {
                        continue;
                    }
                    let sig = match &m.kind {
                        MemberKind::Method(f) | MemberKind::Init(f) => func_signature(src, m.span.start, f),
                        MemberKind::Field { .. } => slice(src, m.span.start, m.span.end),
                        MemberKind::Property { name, ty, set, .. } => {
                            let t = slice(src, ty.span.start, ty.span.end);
                            format!("property {}: {t}{}", name.name, if set.is_some() { "  (get, set)" } else { "  (get)" })
                        }
                        MemberKind::Deinit(_) => continue,
                    };
                    members.push((sig, m.doc.clone().unwrap_or_default()));
                }
                Entry {
                    kind: "type",
                    name: t.name.name.clone(),
                    signature: header_before_members(src, item.span, t.members.first().map(|m| m.span)),
                    doc,
                    members,
                }
            }
            ItemKind::Enum(e) => {
                let mut members: Vec<(String, String)> = e.variants.iter().map(|v| (slice(src, v.span.start, v.span.end), String::new())).collect();
                for m in &e.members {
                    if let MemberKind::Method(f) = &m.kind {
                        if m.vis == Vis::Public {
                            members.push((func_signature(src, m.span.start, f), m.doc.clone().unwrap_or_default()));
                        }
                    }
                }
                let first = e.variants.first().map(|v| v.span);
                Entry { kind: "enum", name: e.name.name.clone(), signature: header_before_members(src, item.span, first), doc, members }
            }
            ItemKind::Interface(i) => {
                let members = i.methods.iter().map(|f| (func_signature(src, f.span.start, f), String::new())).collect();
                Entry {
                    kind: "interface",
                    name: i.name.name.clone(),
                    signature: header_before_members(src, item.span, i.methods.first().map(|f| f.span)),
                    doc,
                    members,
                }
            }
            ItemKind::Alias { name, .. } => {
                Entry { kind: "alias", name: name.name.clone(), signature: slice(src, item.span.start, item.span.end), doc, members: Vec::new() }
            }
            ItemKind::Const { name, .. } => {
                Entry { kind: "const", name: name.name.clone(), signature: slice(src, item.span.start, item.span.end), doc, members: Vec::new() }
            }
            ItemKind::Var { name, .. } => {
                Entry { kind: "var", name: name.name.clone(), signature: slice(src, item.span.start, item.span.end), doc, members: Vec::new() }
            }
            _ => continue,
        };
        entries.push(entry);
    }
    Some(ModuleDoc { name, doc: file.doc.unwrap_or_default(), entries })
}

const CSS: &str = r#"body{margin:0;font:16px/1.55 system-ui,-apple-system,"Segoe UI",sans-serif;color:#1b1f24;background:#fff}
@media (prefers-color-scheme:dark){body{color:#d8dde3;background:#14171a}a{color:#7cc4ff}code,pre{background:#1e2328!important}.sig{background:#1a1f24!important;border-color:#2b3238!important}}
header{padding:18px 32px;border-bottom:1px solid #8883}header b{letter-spacing:.08em}
main{max-width:920px;margin:0 auto;padding:16px 32px 64px}
nav ul{columns:2;padding-left:18px}
h1{font-size:1.7em;margin:.6em 0 .2em}h2{font-size:1.15em;margin:2em 0 .4em}
code,pre{font:14px/1.5 ui-monospace,"Cascadia Mono",Menlo,monospace;background:#f3f5f7;border-radius:4px}
code{padding:1px 4px}pre{padding:12px;overflow:auto}
.sig{display:block;padding:10px 12px;border:1px solid #d9dee3;border-radius:6px;background:#f8fafb;white-space:pre-wrap}
.kind{color:#888;font-size:.8em;text-transform:uppercase;letter-spacing:.06em;margin-right:6px}
.member{margin:.6em 0 .6em 18px}.member .sig{padding:6px 10px}
footer{color:#888;font-size:.85em;margin-top:48px}"#;

fn page(title: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><link rel=\"stylesheet\" href=\"style.css\"></head>\n<body><header><b>VANTA</b> &nbsp;<a href=\"index.html\">Documentation</a></header><main>\n{body}<footer>Generated by vanta doc {}.</footer></main></body></html>\n",
        escape(title),
        crate::cli::VERSION
    )
}

fn module_page(m: &ModuleDoc) -> String {
    let mut b = String::new();
    let _ = writeln!(b, "<h1>module {}</h1>", escape(&m.name));
    b.push_str(&render_doc(&m.doc));
    if m.entries.is_empty() {
        b.push_str("<p>This module has no public items.</p>\n");
    }
    for e in &m.entries {
        let _ = writeln!(b, "<h2 id=\"{}\"><span class=\"kind\">{}</span>{}</h2>", escape(&e.name), e.kind, escape(&e.name));
        let _ = writeln!(b, "<code class=\"sig\">{}</code>", escape(&e.signature));
        b.push_str(&render_doc(&e.doc));
        for (sig, doc) in &e.members {
            let _ = writeln!(b, "<div class=\"member\"><code class=\"sig\">{}</code>{}</div>", escape(sig), render_doc(doc));
        }
    }
    page(&format!("{} — Vanta", m.name), &b)
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "va") && !p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("_test")) {
            out.push(p);
        }
    }
}

/// Generates documentation for every `.va` file under `src_dir` into `out_dir`.
pub fn generate(src_dir: &Path, out_dir: &Path, title: &str) -> Result<usize, String> {
    let mut files = Vec::new();
    collect_files(src_dir, &mut files);
    let mut modules: BTreeMap<String, ModuleDoc> = BTreeMap::new();
    for f in &files {
        let src = fs::read_to_string(f).map_err(|e| format!("cannot read `{}`: {e}", f.display()))?;
        let hint = f.strip_prefix(src_dir).unwrap_or(f).with_extension("").to_string_lossy().replace(['/', '\\'], ".");
        if let Some(m) = document_file(&src, &hint) {
            // Modules split across several files are merged.
            match modules.get_mut(&m.name) {
                Some(existing) => {
                    if existing.doc.is_empty() {
                        existing.doc = m.doc;
                    }
                    existing.entries.extend(m.entries);
                }
                None => {
                    modules.insert(m.name.clone(), m);
                }
            }
        }
    }
    fs::create_dir_all(out_dir).map_err(|e| format!("cannot create `{}`: {e}", out_dir.display()))?;
    fs::write(out_dir.join("style.css"), CSS).map_err(|e| e.to_string())?;
    let mut index = format!("<h1>{}</h1>\n<nav><ul>\n", escape(title));
    for m in modules.values() {
        let file = format!("{}.html", m.name);
        let _ = writeln!(index, "<li><a href=\"{}\">{}</a> — {}</li>", escape(&file), escape(&m.name), escape(&summary(&m.doc)));
        fs::write(out_dir.join(&file), module_page(m)).map_err(|e| e.to_string())?;
    }
    index.push_str("</ul></nav>\n");
    fs::write(out_dir.join("index.html"), page(title, &index)).map_err(|e| e.to_string())?;
    Ok(modules.len())
}

pub fn command(args: &[String], term: &Term) -> i32 {
    let mut out: Option<PathBuf> = None;
    let mut std_lib = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                out = args.get(i).map(PathBuf::from);
            }
            "--std" => std_lib = true,
            other => {
                term.error(&format!("unknown argument `{other}`"));
                return 2;
            }
        }
        i += 1;
    }
    let (src, title, default_out) = if std_lib {
        (crate::paths::stdlib_dir(), "Vanta standard library".to_string(), PathBuf::from("build/doc/std"))
    } else {
        match crate::pkg::manifest::Manifest::find(Path::new(".")) {
            Ok(m) => (m.dir.join("src"), format!("{} {}", m.package.name, m.package.version), m.output_dir().join("doc")),
            Err(e) => {
                e.report(term);
                return 2;
            }
        }
    };
    let out = out.unwrap_or(default_out);
    match generate(&src, &out, &title) {
        Ok(n) => {
            term.status(
                Tone::Good,
                "Documented",
                &format!("{n} module{} in {}", if n == 1 { "" } else { "s" }, crate::pkg::display_path(&out.join("index.html"))),
            );
            0
        }
        Err(e) => {
            term.error(&e);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_public_items_only() {
        let src = "/// Geometry helpers.\nmodule geo\n\n/// Adds.\npublic func add(a, b: i32) -> i32 = a + b\nfunc hidden() []\n\n/// A point.\npublic type Point [\n    public x: i32\n    y: i32\n    /// Length.\n    public func len() -> i32 = x\n]\n";
        let m = document_file(src, "geo").unwrap();
        assert_eq!(m.name, "geo");
        assert_eq!(m.entries.len(), 2);
        assert_eq!(m.entries[0].signature, "public func add(a, b: i32) -> i32");
        assert_eq!(m.entries[1].signature, "public type Point");
        assert_eq!(m.entries[1].members.len(), 2);
        assert!(render_doc("Use `x`.\n\n```\na = 1\n```").contains("<code>x</code>"));
    }
}
