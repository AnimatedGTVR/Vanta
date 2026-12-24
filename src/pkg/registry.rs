//! Package registries.
//!
//! # Registry protocol, version 1
//!
//! A registry is a directory, or a git repository whose default branch holds
//! that directory, laid out as:
//!
//! ```text
//! registry.toml
//! index/<package>.toml
//! ```
//!
//! `registry.toml` identifies the registry:
//!
//! ```toml
//! name = "corp"      # must equal the name it is configured under
//! protocol = 1
//! ```
//!
//! Each `index/<package>.toml` lists the published versions of one package:
//!
//! ```toml
//! description = "Growable arrays"      # optional, shown by `vanta search`
//!
//! [[version]]
//! version = "0.1.0"
//! checksum = "sha256:<64 hex digits>"  # package checksum (see `sha256`)
//! git = "https://git.example.com/vector.git"
//! rev = "<full commit id>"
//! dependencies = { alloc = "^0.1" }    # informational; vanta.toml is authoritative
//! yanked = false
//!
//! [[version]]
//! version = "0.2.0"
//! checksum = "sha256:..."
//! path = "packages/vector-0.2.0"       # a directory inside the registry instead of git
//! ```
//!
//! A version's source is either `git` + `rev` (a full commit id; branches and
//! tags are not allowed because they move) or `path`, a relative directory
//! inside the registry (absolute paths, `..` and links leading outside are
//! rejected). The fetched package must hash to `checksum` and its manifest
//! must carry the same name and version, or installation fails. Yanked
//! versions are only used when a lockfile already pins them.
//!
//! Registries are configured per user in `config.toml`:
//!
//! ```toml
//! [registries.corp]
//! index = "https://git.example.com/vanta-registry.git"   # or a directory
//! ```
//!
//! and selected per dependency with `registry = "corp"`.
//!
//! The built-in registry `srclib` is the toolchain's bundled source library,
//! [`crate::paths::srclib_dir`]. It needs no index: every immediate
//! subdirectory containing a `vanta.toml` is one package version, and its
//! checksum is computed from the files on disk. There is no public online
//! registry; only `srclib` and configured registries exist.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::config::RegistryConfig;
use super::git::{self, GitCache};
use super::manifest::{GitRef, MANIFEST_FILE, Manifest};
use super::semver::{Version, VersionReq};
use super::toml::{self, Value};
use super::{PkgDiagnostic, PkgError, validate_name};
use crate::term::Term;

pub const SRCLIB: &str = "srclib";

/// Where a registry version's files come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionOrigin {
    Dir(PathBuf),
    Git { url: String, rev: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegistryVersion {
    pub name: String,
    pub version: Version,
    /// The published checksum; `None` for `srclib`, which is hashed on use.
    pub checksum: Option<String>,
    pub origin: VersionOrigin,
    pub dependencies: Vec<(String, VersionReq)>,
    pub yanked: bool,
    pub description: Option<String>,
}

pub struct Registry {
    pub name: String,
    /// Directory or URL, for messages.
    pub location: String,
    root: PathBuf,
    srclib: bool,
    srclib_index: Option<BTreeMap<String, Vec<RegistryVersion>>>,
    /// Problems found while reading `srclib` (packages that were skipped).
    pub warnings: Vec<String>,
}

impl Registry {
    /// The bundled source library.
    pub fn srclib() -> Registry {
        let root = crate::paths::srclib_dir();
        Registry {
            name: SRCLIB.into(),
            location: root.display().to_string(),
            root,
            srclib: true,
            srclib_index: None,
            warnings: Vec::new(),
        }
    }

    /// Opens a configured registry, fetching its index when it is a git
    /// repository (from the cache only when offline).
    pub fn open(
        config: &RegistryConfig,
        git: &mut GitCache,
        term: &Term,
    ) -> Result<Registry, PkgError> {
        let root = if git::is_remote(&config.index) {
            let label = format!("registry {}", config.name);
            let commit = git.resolve(&config.index, &GitRef::DefaultBranch, None, &label, term)?;
            git.checkout(&config.index, &commit, &format!("registry-{}", config.name))?
        } else {
            PathBuf::from(&config.index)
        };
        let manifest = root.join("registry.toml");
        let text = fs::read_to_string(&manifest).map_err(|e| {
            PkgError::io(
                format!(
                    "registry `{}` has no readable registry.toml at {}",
                    config.name,
                    super::redact_url(&config.index)
                ),
                e,
            )
        })?;
        let doc = toml::parse(&text).map_err(|e| diag(&manifest, e.pos, e.message))?;
        let name = doc.root.get("name").and_then(|i| i.as_str());
        let protocol = doc.root.get("protocol").and_then(|i| i.as_integer());
        if protocol != Some(1) {
            return Err(PkgError::msg(format!(
                "registry `{}` uses protocol {}, but this vanta understands protocol 1",
                config.name,
                protocol.map_or("(missing)".to_string(), |p| p.to_string())
            )));
        }
        if name != Some(config.name.as_str()) {
            return Err(PkgError::msg(format!(
                "the registry configured as `{}` calls itself `{}`",
                config.name,
                name.unwrap_or("(no name)")
            ))
            .with_help("fix the name in config.toml or the registry's registry.toml"));
        }
        Ok(Registry {
            name: config.name.clone(),
            location: super::redact_url(&config.index),
            root,
            srclib: false,
            srclib_index: None,
            warnings: Vec::new(),
        })
    }

    /// All versions of `name`, oldest first. An unknown package has none.
    pub fn versions(&mut self, name: &str) -> Result<Vec<RegistryVersion>, PkgError> {
        if self.srclib {
            return Ok(self.srclib_index().get(name).cloned().unwrap_or_default());
        }
        if validate_name(name).is_err() {
            return Ok(Vec::new());
        }
        let path = self.root.join("index").join(format!("{name}.toml"));
        match fs::read_to_string(&path) {
            Ok(text) => self.parse_index(name, &text, &path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(PkgError::io(format!("cannot read `{}`", path.display()), e)),
        }
    }

    /// The newest version of every package, for `vanta search`.
    pub fn latest_of_all(&mut self) -> Result<Vec<RegistryVersion>, PkgError> {
        let names: Vec<String> = if self.srclib {
            self.srclib_index().keys().cloned().collect()
        } else {
            let mut names = Vec::new();
            if let Ok(entries) = fs::read_dir(self.root.join("index")) {
                for entry in entries.flatten() {
                    let file = entry.file_name().to_string_lossy().into_owned();
                    if let Some(name) = file.strip_suffix(".toml") {
                        names.push(name.to_string());
                    }
                }
            }
            names.sort();
            names
        };
        let mut out = Vec::new();
        for name in names {
            let versions = self.versions(&name)?;
            let best = versions
                .iter()
                .rev()
                .find(|v| !v.yanked && !v.version.is_prerelease())
                .or_else(|| versions.iter().rev().find(|v| !v.yanked));
            if let Some(v) = best {
                out.push(v.clone());
            }
        }
        Ok(out)
    }

    fn srclib_index(&mut self) -> &BTreeMap<String, Vec<RegistryVersion>> {
        if self.srclib_index.is_none() {
            let mut index: BTreeMap<String, Vec<RegistryVersion>> = BTreeMap::new();
            let mut dirs: Vec<PathBuf> = fs::read_dir(&self.root)
                .map(|entries| entries.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            dirs.sort();
            for dir in dirs {
                let manifest_path = dir.join(MANIFEST_FILE);
                if !manifest_path.is_file() {
                    continue;
                }
                match Manifest::load(&manifest_path) {
                    Ok(m) => {
                        index
                            .entry(m.package.name.clone())
                            .or_default()
                            .push(RegistryVersion {
                                name: m.package.name.clone(),
                                version: m.package.version.clone(),
                                checksum: None,
                                origin: VersionOrigin::Dir(m.dir.clone()),
                                dependencies: Vec::new(),
                                yanked: false,
                                description: m.package.description.clone(),
                            })
                    }
                    Err(e) => self
                        .warnings
                        .push(format!("skipped `{}` in srclib: {e}", dir.display())),
                }
            }
            for versions in index.values_mut() {
                versions.sort_by(|a, b| a.version.cmp(&b.version));
                versions.dedup_by(|a, b| {
                    let dup = a.version == b.version;
                    if dup {
                        self.warnings.push(format!(
                            "srclib contains `{} v{}` twice; using the first copy",
                            a.name, a.version
                        ));
                    }
                    dup
                });
            }
            self.srclib_index = Some(index);
        }
        self.srclib_index.as_ref().expect("just built")
    }

    fn parse_index(
        &self,
        name: &str,
        text: &str,
        path: &Path,
    ) -> Result<Vec<RegistryVersion>, PkgError> {
        let doc = toml::parse(text).map_err(|e| diag(path, e.pos, e.message))?;
        if let Some(item) = doc.root.get("name")
            && item.as_str() != Some(name)
        {
            return Err(diag(
                path,
                item.pos,
                format!("index file for `{name}` names another package"),
            ));
        }
        let description = doc
            .root
            .get("description")
            .and_then(|i| i.as_str())
            .map(String::from);
        let mut out = Vec::new();
        let Some(versions) = doc.root.get("version") else {
            return Ok(out);
        };
        let Some(array) = versions.as_array().filter(|a| a.of_tables) else {
            return Err(diag(
                path,
                versions.pos,
                "`version` must be written as [[version]] tables",
            ));
        };
        for item in &array.items {
            let Some(t) = item.as_table() else { continue };
            for e in &t.entries {
                if ![
                    "version",
                    "checksum",
                    "git",
                    "rev",
                    "path",
                    "dependencies",
                    "yanked",
                ]
                .contains(&e.key.as_str())
                {
                    return Err(diag(
                        path,
                        e.key_pos,
                        format!("unknown key `{}` in [[version]]", e.key),
                    ));
                }
            }
            let str_field = |key: &str| t.get(key).map(|i| (i.as_str(), i.pos));
            let version = match str_field("version") {
                Some((Some(v), pos)) => Version::parse(v).map_err(|e| diag(path, pos, e))?,
                _ => return Err(diag(path, item.pos, "[[version]] needs a `version` string")),
            };
            let checksum = match str_field("checksum") {
                Some((Some(c), pos)) => {
                    let hex = c.strip_prefix("sha256:").unwrap_or("");
                    if hex.len() != 64
                        || !hex
                            .bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    {
                        return Err(diag(
                            path,
                            pos,
                            "`checksum` must be `sha256:` followed by 64 lowercase hex digits",
                        ));
                    }
                    c.to_string()
                }
                _ => {
                    return Err(diag(
                        path,
                        item.pos,
                        format!("version {version} needs a `checksum`"),
                    ));
                }
            };
            let origin = match (str_field("git"), str_field("rev"), str_field("path")) {
                (Some((Some(url), upos)), rev, None) => {
                    git::validate_url(url)
                        .map_err(|e| diag(path, upos, format!("unsupported git URL: {e}")))?;
                    match rev {
                        Some((Some(r), rpos)) => {
                            let full = (r.len() == 40 || r.len() == 64)
                                && r.bytes().all(|b| b.is_ascii_hexdigit());
                            if !full {
                                return Err(diag(path, rpos, "`rev` must be a full commit id"));
                            }
                            VersionOrigin::Git {
                                url: url.to_string(),
                                rev: r.to_ascii_lowercase(),
                            }
                        }
                        _ => {
                            return Err(diag(
                                path,
                                upos,
                                format!("version {version} has `git` but no `rev`"),
                            ));
                        }
                    }
                }
                (None, None, Some((Some(p), ppos))) => {
                    VersionOrigin::Dir(self.safe_path(p).map_err(|e| diag(path, ppos, e))?)
                }
                _ => {
                    return Err(diag(
                        path,
                        item.pos,
                        format!("version {version} needs either `git` and `rev`, or `path`"),
                    ));
                }
            };
            let mut dependencies = Vec::new();
            if let Some(deps) = t.get("dependencies") {
                let Some(table) = deps.as_table() else {
                    return Err(diag(path, deps.pos, "`dependencies` must be a table"));
                };
                for e in &table.entries {
                    let req = match &e.item.value {
                        Value::String(s) => {
                            VersionReq::parse(s).map_err(|err| diag(path, e.item.pos, err))?
                        }
                        _ => {
                            return Err(diag(
                                path,
                                e.item.pos,
                                "dependency requirements must be strings",
                            ));
                        }
                    };
                    dependencies.push((e.key.clone(), req));
                }
            }
            let yanked = match t.get("yanked") {
                Some(i) => i
                    .as_bool()
                    .ok_or_else(|| diag(path, i.pos, "`yanked` must be a boolean"))?,
                None => false,
            };
            out.push(RegistryVersion {
                name: name.to_string(),
                version,
                checksum: Some(checksum),
                origin,
                dependencies,
                yanked,
                description: description.clone(),
            });
        }
        out.sort_by(|a, b| a.version.cmp(&b.version));
        Ok(out)
    }

    /// Resolves a `path` from an index entry, refusing anything that could
    /// leave the registry directory.
    fn safe_path(&self, p: &str) -> Result<PathBuf, String> {
        let rel = Path::new(p);
        if p.is_empty()
            || rel.is_absolute()
            || p.starts_with('/')
            || p.starts_with('\\')
            || rel.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!(
                "`path = \"{p}\"` must be a plain relative path inside the registry"
            ));
        }
        let joined = self.root.join(rel);
        let root = super::canonical(&self.root).map_err(|e| e.to_string())?;
        let real = super::canonical(&joined)
            .map_err(|_| format!("`{p}` does not exist in the registry"))?;
        if !real.starts_with(&root) {
            return Err(format!("`{p}` leads outside the registry"));
        }
        Ok(real)
    }
}

fn diag(path: &Path, pos: toml::Pos, message: impl Into<String>) -> PkgError {
    PkgError::Diagnostics(vec![PkgDiagnostic::new(path, pos, message)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_registry(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vanta-reg-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("index")).unwrap();
        fs::create_dir_all(dir.join("packages/vector-0.1.0")).unwrap();
        fs::write(dir.join("registry.toml"), "name = \"corp\"\nprotocol = 1\n").unwrap();
        dir
    }

    fn open(dir: &Path) -> Registry {
        let config = RegistryConfig {
            name: "corp".into(),
            index: dir.to_string_lossy().into_owned(),
        };
        let mut git = GitCache::new(&dir.join("cache"), true);
        Registry::open(&config, &mut git, &Term::plain()).unwrap()
    }

    #[test]
    fn reads_index() {
        let dir = temp_registry("ok");
        let sum = format!("sha256:{}", "a".repeat(64));
        fs::write(
            dir.join("index/vector.toml"),
            format!(
                "description = \"Arrays\"\n[[version]]\nversion = \"0.2.0\"\nchecksum = \"{sum}\"\ngit = \"https://example.com/v.git\"\nrev = \"{}\"\nyanked = true\n\
                 [[version]]\nversion = \"0.1.0\"\nchecksum = \"{sum}\"\npath = \"packages/vector-0.1.0\"\ndependencies = {{ alloc = \"^0.1\" }}\n",
                "b".repeat(40)
            ),
        )
        .unwrap();
        let mut reg = open(&dir);
        let versions = reg.versions("vector").unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].version, Version::new(0, 1, 0));
        assert!(matches!(versions[0].origin, VersionOrigin::Dir(_)));
        assert_eq!(versions[0].dependencies[0].0, "alloc");
        assert!(versions[1].yanked);
        assert!(reg.versions("missing").unwrap().is_empty());
        let latest = reg.latest_of_all().unwrap();
        assert_eq!(latest[0].version, Version::new(0, 1, 0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_escaping_paths() {
        let dir = temp_registry("escape");
        let sum = format!("sha256:{}", "a".repeat(64));
        for bad in ["../outside", "/etc", "packages/../../x"] {
            fs::write(
                dir.join("index/evil.toml"),
                format!(
                    "[[version]]\nversion = \"0.1.0\"\nchecksum = \"{sum}\"\npath = \"{bad}\"\n"
                ),
            )
            .unwrap();
            let err = open(&dir).versions("evil").unwrap_err();
            assert!(
                err.to_string().contains("plain relative path"),
                "{bad}: {err}"
            );
        }
        fs::write(
            dir.join("index/evil.toml"),
            format!("[[version]]\nversion = \"0.1.0\"\nchecksum = \"{sum}\"\ngit = \"https://x/y\"\nrev = \"main\"\n"),
        )
        .unwrap();
        assert!(
            open(&dir)
                .versions("evil")
                .unwrap_err()
                .to_string()
                .contains("full commit")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checks_identity() {
        let dir = temp_registry("identity");
        fs::write(
            dir.join("registry.toml"),
            "name = \"other\"\nprotocol = 1\n",
        )
        .unwrap();
        let config = RegistryConfig {
            name: "corp".into(),
            index: dir.to_string_lossy().into_owned(),
        };
        let mut git = GitCache::new(&dir.join("cache"), true);
        let err = Registry::open(&config, &mut git, &Term::plain())
            .err()
            .unwrap();
        assert!(err.to_string().contains("calls itself `other`"));
        fs::write(dir.join("registry.toml"), "name = \"corp\"\nprotocol = 2\n").unwrap();
        let err = Registry::open(&config, &mut git, &Term::plain())
            .err()
            .unwrap();
        assert!(err.to_string().contains("protocol 2"));
        let _ = fs::remove_dir_all(&dir);
    }
}
