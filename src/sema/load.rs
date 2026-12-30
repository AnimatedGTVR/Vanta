//! Finding, reading and parsing modules.
//!
//! `use a.b` resolves against the module roots in order. Within a root, module
//! `a.b` is the file `a/b.va`, or every `.va` file directly inside the
//! directory `a/b/` (a multi-file module). A root may have a prefix: the
//! standard library root has prefix `std`, a dependency `vector` has prefix
//! `vector` and its entry module `src/lib.va` is `use vector`.

use crate::diag::{Diagnostic, FileId, SourceFile, SourceMap};
use crate::syntax::{ast, lexer, parser};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Root {
    /// Module path prefix: `""` for the current package, `std`, or a dependency name.
    pub prefix: String,
    pub dir: PathBuf,
    /// Package that owns the root (for `internal` visibility).
    pub package: String,
    /// The module named exactly by `prefix` (a library's `src/lib.va`).
    pub entry: Option<PathBuf>,
}

pub struct LoadedModule {
    pub name: String,
    pub package: String,
    pub files: Vec<(FileId, ast::File)>,
}

pub struct Loader<'a> {
    pub roots: &'a [Root],
    pub sources: &'a mut SourceMap,
    pub display_base: Option<PathBuf>,
    pub diagnostics: Vec<Diagnostic>,
    cache: HashMap<String, Option<usize>>,
    pub modules: Vec<LoadedModule>,
}

impl<'a> Loader<'a> {
    pub fn new(roots: &'a [Root], sources: &'a mut SourceMap, display_base: Option<PathBuf>) -> Loader<'a> {
        Loader { roots, sources, display_base, diagnostics: Vec::new(), cache: HashMap::new(), modules: Vec::new() }
    }

    fn display(&self, path: &Path) -> String {
        if let Some(base) = &self.display_base {
            if let Ok(rel) = path.strip_prefix(base) {
                return rel.to_string_lossy().replace('\\', "/");
            }
        }
        path.to_string_lossy().replace('\\', "/")
    }

    /// Parses one file into the source map.
    pub fn parse_file(&mut self, path: &Path) -> Option<(FileId, ast::File)> {
        let text = match files::read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(t) => t,
                Err(_) => {
                    self.diagnostics.push(Diagnostic::error("V0100", format!("{} is not valid UTF-8", path.display())));
                    return None;
                }
            },
            Err(e) => {
                self.diagnostics.push(Diagnostic::error("V0500", format!("cannot read {}: {e}", path.display())));
                return None;
            }
        };
        let display = self.display(path);
        let id = self.sources.add(SourceFile::new(path.to_path_buf(), display, text));
        let text = &self.sources.get(id).text;
        match lexer::lex(text, id) {
            Ok(lexed) => {
                let (file, errors) = parser::parse(text, &lexed, id);
                let failed = !errors.is_empty();
                self.diagnostics.extend(errors);
                if failed {
                    return Some((id, ast::File { module: file.module, doc: None, uses: file.uses, items: file.items }));
                }
                Some((id, file))
            }
            Err(d) => {
                self.diagnostics.push(d);
                None
            }
        }
    }

    /// Loads the entry file as module `name`.
    pub fn load_entry(&mut self, path: &Path, package: &str) -> Option<usize> {
        let (id, file) = self.parse_file(path)?;
        let name = file.module.as_ref().map(|(p, _)| p.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".")).unwrap_or_else(|| "main".to_string());
        let index = self.modules.len();
        self.modules.push(LoadedModule { name: name.clone(), package: package.to_string(), files: vec![(id, file)] });
        self.cache.insert(format!("@entry:{name}"), Some(index));
        Some(index)
    }

    /// Finds and loads module `path` (dotted), returning its index.
    pub fn load(&mut self, path: &str, from_package: &str) -> Option<usize> {
        let key = format!("{from_package}:{path}");
        if let Some(cached) = self.cache.get(&key) {
            return *cached;
        }
        let found = self.locate(path, from_package);
        let result = match found {
            Some((canonical, package, files)) => {
                if let Some(existing) = self.modules.iter().position(|m| m.name == canonical) {
                    Some(existing)
                } else {
                    let mut parsed = Vec::new();
                    for file in files {
                        if let Some(p) = self.parse_file(&file) {
                            parsed.push(p);
                        }
                    }
                    let index = self.modules.len();
                    self.modules.push(LoadedModule { name: canonical, package, files: parsed });
                    Some(index)
                }
            }
            None => None,
        };
        self.cache.insert(key, result);
        result
    }

    /// Candidate module locations: the importing package's own root first, then
    /// prefixed roots by their first segment.
    fn locate(&self, path: &str, from_package: &str) -> Option<(String, String, Vec<PathBuf>)> {
        let segments: Vec<&str> = path.split('.').collect();
        // The importing package's own unprefixed root.
        for root in self.roots.iter().filter(|r| r.prefix.is_empty() && r.package == from_package) {
            if let Some(files) = module_files(&root.dir, &segments) {
                return Some((canonical_name(&root.prefix, path, &root.package, from_package), root.package.clone(), files));
            }
        }
        for root in self.roots.iter().filter(|r| !r.prefix.is_empty()) {
            let prefix: Vec<&str> = root.prefix.split('.').collect();
            if segments.len() < prefix.len() || segments[..prefix.len()] != prefix[..] {
                continue;
            }
            let rest = &segments[prefix.len()..];
            if rest.is_empty() {
                if let Some(entry) = &root.entry {
                    if files::is_file(entry) {
                        return Some((path.to_string(), root.package.clone(), vec![entry.clone()]));
                    }
                }
                continue;
            }
            if let Some(files) = module_files(&root.dir, rest) {
                return Some((path.to_string(), root.package.clone(), files));
            }
        }
        None
    }
}

fn canonical_name(prefix: &str, path: &str, package: &str, _from: &str) -> String {
    if prefix.is_empty() { format!("{package}::{path}") } else { path.to_string() }
}

fn module_files(dir: &Path, segments: &[&str]) -> Option<Vec<PathBuf>> {
    if segments.iter().any(|s| s.is_empty() || s.starts_with('.')) {
        return None;
    }
    let mut file = dir.to_path_buf();
    for s in segments {
        file.push(s);
    }
    let single = file.with_extension("va");
    if files::is_file(&single) {
        return Some(vec![single]);
    }
    if files::is_dir(&file) {
        let mut files: Vec<PathBuf> = files::list(&file)
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "va") && files::is_file(p))
            .filter(|p| !p.file_stem().is_some_and(|s| s.to_string_lossy().ends_with("_test")))
            .collect();
        files.sort();
        if !files.is_empty() {
            return Some(files);
        }
    }
    None
}

/// Where source files come from: the disk, or (for the browser playground,
/// which has no file system) a set of files held in memory.
pub mod files {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    thread_local! {
        static MEMORY: RefCell<Option<BTreeMap<PathBuf, String>>> = const { RefCell::new(None) };
    }

    /// Reads all source files from `files` instead of the disk, on this thread.
    pub fn use_memory(files: BTreeMap<PathBuf, String>) {
        MEMORY.with(|m| *m.borrow_mut() = Some(files));
    }

    fn with_memory<T>(f: impl FnOnce(&BTreeMap<PathBuf, String>) -> T) -> Option<T> {
        MEMORY.with(|m| m.borrow().as_ref().map(f))
    }

    pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
        match with_memory(|m| m.get(path).map(|t| t.clone().into_bytes())) {
            Some(Some(bytes)) => Ok(bytes),
            Some(None) => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no such file")),
            None => std::fs::read(path),
        }
    }

    pub fn is_file(path: &Path) -> bool {
        with_memory(|m| m.contains_key(path)).unwrap_or_else(|| path.is_file())
    }

    pub fn is_dir(path: &Path) -> bool {
        with_memory(|m| m.keys().any(|k| k.starts_with(path) && k != path)).unwrap_or_else(|| path.is_dir())
    }

    /// The entries directly inside a directory.
    pub fn list(dir: &Path) -> Vec<PathBuf> {
        if let Some(found) = with_memory(|m| m.keys().filter(|k| k.parent() == Some(dir)).cloned().collect()) {
            return found;
        }
        std::fs::read_dir(dir).map(|it| it.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default()
    }
}
