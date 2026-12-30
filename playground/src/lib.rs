//! The Vanta compiler for the browser playground.
//!
//! The page writes the program into memory from `alloc`, calls `run` with an
//! action, and reads a JSON result from `result_ptr`/`result_len`:
//!
//! ```json
//! {"ok": true, "output": "warnings...", "c": "...", "diagnostics": [{"line": 3, ...}]}
//! ```
//!
//! Actions: 0 checks the program, 1 also generates C (`c`), 2 formats it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use vanta::diag::{Severity, SourceMap};
use vanta::lsp::Json;
use vanta::sema::{self, load};

include!(concat!(env!("OUT_DIR"), "/stdlib.rs"));

static mut RESULT: Vec<u8> = Vec::new();

/// Memory the page writes the program into.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[no_mangle]
pub extern "C" fn result_ptr() -> *const u8 {
    // SAFETY: wasm runs one thread; the page reads the result before the next call.
    unsafe { (*std::ptr::addr_of!(RESULT)).as_ptr() }
}

#[no_mangle]
pub extern "C" fn result_len() -> usize {
    // SAFETY: as above.
    unsafe { (*std::ptr::addr_of!(RESULT)).len() }
}

/// Runs an action on the program at `ptr` (`len` bytes, UTF-8); frees it.
///
/// # Safety
/// `ptr` must come from `alloc(len)`, with all `len` bytes written.
#[no_mangle]
pub unsafe extern "C" fn run(ptr: *mut u8, len: usize, action: u32) {
    // SAFETY: `ptr` came from `alloc(len)` and the page filled all `len` bytes.
    let bytes = unsafe { Vec::from_raw_parts(ptr, len, len) };
    let source = String::from_utf8_lossy(&bytes).into_owned();
    let result = match action {
        2 => format(&source),
        _ => compile(&source, action == 1),
    };
    let mut text = String::new();
    result.write(&mut text);
    // SAFETY: as above.
    unsafe { *std::ptr::addr_of_mut!(RESULT) = text.into_bytes() };
}

fn obj(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn format(source: &str) -> Json {
    match vanta::fmt::format_source(source) {
        Ok(text) => obj(vec![("ok", Json::Bool(true)), ("output", Json::Str(text)), ("diagnostics", Json::Arr(Vec::new()))]),
        Err(message) => obj(vec![("ok", Json::Bool(false)), ("output", Json::Str(message)), ("diagnostics", Json::Arr(Vec::new()))]),
    }
}

fn compile(source: &str, emit_c: bool) -> Json {
    let mut files = BTreeMap::new();
    for (path, text) in STD {
        files.insert(PathBuf::from("/std").join(path), text.to_string());
    }
    files.insert(PathBuf::from("/playground/main.va"), source.to_string());
    load::files::use_memory(files);

    let options = sema::Options {
        roots: vec![
            load::Root { prefix: "std".into(), dir: "/std".into(), package: "std".into(), entry: None },
            load::Root { prefix: String::new(), dir: "/playground".into(), package: "playground".into(), entry: None },
        ],
        entry: "/playground/main.va".into(),
        package: "playground".into(),
        target: sema::Target { os: "linux".into(), arch: "x86_64".into(), freestanding: false, debug: true, contracts: true, test: false },
        display_base: Some("/playground".into()),
        extra_entries: Vec::new(),
        require_main: true,
    };
    let (program, diags, sources) = sema::analyze(&options);
    let term = vanta::term::Term::plain();
    let mut report = String::new();
    let mut list = Vec::new();
    for d in &diags.list {
        report.push_str(&d.render(&sources, &term));
        report.push('\n');
        if let Some(j) = diagnostic_json(d, &sources) {
            list.push(j);
        }
    }
    let ok = !diags.has_errors() && program.is_some();
    let mut c = String::new();
    if ok && emit_c {
        let mut program = program.unwrap();
        let cg =
            vanta::codegen::CgOptions { debug: true, contracts: true, line_directives: true, test: false, freestanding: false, library: false, portable: true };
        c = vanta::codegen::generate(&mut program, &cg).c_source;
    }
    obj(vec![("ok", Json::Bool(ok)), ("output", Json::Str(report)), ("c", Json::Str(c)), ("diagnostics", Json::Arr(list))])
}

/// A diagnostic in the program itself, as a position the editor can mark.
fn diagnostic_json(d: &vanta::diag::Diagnostic, sources: &SourceMap) -> Option<Json> {
    let label = d.primary.as_ref()?;
    let file = sources.get(label.file);
    if file.path != std::path::Path::new("/playground/main.va") {
        return None;
    }
    let (line, column) = file.line_col(label.span.start);
    let (end_line, end_column) = file.line_col(label.span.end.max(label.span.start + 1));
    let severity = match d.severity {
        Severity::Error => "error",
        _ => "warning",
    };
    Some(obj(vec![
        ("line", Json::Num(line as f64)),
        ("column", Json::Num(column as f64)),
        ("endLine", Json::Num(end_line as f64)),
        ("endColumn", Json::Num(end_column as f64)),
        ("severity", Json::Str(severity.into())),
        ("code", Json::Str(d.code.into())),
        ("message", Json::Str(d.message.clone())),
    ]))
}
