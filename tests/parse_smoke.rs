use vanta::diag::{FileId, SourceFile, SourceMap};
use vanta::syntax::{lexer, parser};

#[test]
fn smoke() {
    let path = std::env::var("VANTA_PARSE").unwrap_or_default();
    if path.is_empty() { return; }
    let text = std::fs::read_to_string(&path).unwrap();
    let mut sm = SourceMap::default();
    let id = sm.add(SourceFile::new(path.clone().into(), path.clone(), text.clone()));
    let lexed = lexer::lex(&text, id).unwrap();
    let (file, errs) = parser::parse(&text, &lexed, id);
    for e in &errs { eprintln!("{}", e.render(&sm, &vanta::term::Term::plain())); }
    eprintln!("items: {}", file.items.len());
    assert!(errs.is_empty());
    let _ = FileId(0);
}
