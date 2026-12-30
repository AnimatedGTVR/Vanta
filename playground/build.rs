// Embeds the standard library sources, so the playground needs no files.
use std::fmt::Write;
use std::path::Path;

fn walk(dir: &Path, root: &Path, out: &mut String) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, root, out);
        } else if p.extension().is_some_and(|x| x == "va") {
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            writeln!(out, "    ({rel:?}, include_str!({:?})),", p.canonicalize().unwrap().display().to_string()).unwrap();
        }
    }
}

fn main() {
    let std_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../stdlib");
    let mut out = String::from("pub const STD: &[(&str, &str)] = &[\n");
    walk(&std_dir, &std_dir, &mut out);
    out.push_str("];\n");
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("stdlib.rs"), out).unwrap();
    println!("cargo:rerun-if-changed=../stdlib");
}
