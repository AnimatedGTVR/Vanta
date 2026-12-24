//! `vanta.toml`: the project manifest.
//!
//! ```toml
//! [package]
//! name = "example"          # required: [a-z][a-z0-9_-]*, at most 64 characters
//! version = "0.1.0"         # required: semantic version
//! description = "A Vanta application"
//! license = "MIT"
//! authors = ["Ada <ada@example.com>"]
//! repository = "https://example.com/example"
//! kind = "bin"              # "bin" or "lib"; inferred when absent
//!
//! [build]
//! entry = "src/main.va"     # default: src/main.va (bin) or src/lib.va (lib)
//! output = "build"
//! target = "native"         # native, x86_64-linux, x86_64-windows, aarch64-linux, freestanding
//! cc = "clang"              # C compiler for the C backend (see config precedence)
//!
//! [dependencies]
//! vector = "0.1.0"                                   # registry `srclib`, ^0.1.0
//! matrix = { version = "^0.2", registry = "corp" }   # a configured registry
//! local = { path = "../local" }
//! remote = { git = "https://example.com/x/remote", tag = "v1.0.0" }  # or rev / branch
//!
//! [dev-dependencies]        # only for the project itself (tests, examples)
//!
//! [profile.debug]           # optimization 0, debug, contracts
//! [profile.release]         # optimization 3, lto, strip
//! [profile.small]           # a custom profile
//! inherits = "release"
//! optimization = "z"
//!
//! [target.linux]
//! link = ["pthread"]        # extra native libraries
//! [target.linux.dependencies]
//! ```
//!
//! When `kind` is absent a package is a library if `src/lib.va` exists and
//! `src/main.va` does not. Unknown keys, unknown tables and values of the
//! wrong type are errors, reported with their location and, for likely typos,
//! the key that was probably meant.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::semver::{Version, VersionReq};
use super::toml::{self, Item, Pos, Table, Value};
use super::{PkgDiagnostic, PkgError, did_you_mean, validate_identifier, validate_name};

pub const MANIFEST_FILE: &str = "vanta.toml";

/// Operating systems accepted in `[target.<os>]`.
pub const TARGET_OSES: &[&str] = &["linux", "windows", "macos", "freestanding"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    Bin,
    Lib,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: Version,
    pub description: Option<String>,
    pub license: Option<String>,
    pub authors: Vec<String>,
    pub repository: Option<String>,
    pub kind: Option<PackageKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTarget {
    Native,
    X86_64Linux,
    X86_64Windows,
    Aarch64Linux,
    Freestanding,
}

impl BuildTarget {
    pub const NAMES: &'static [&'static str] = &[
        "native",
        "x86_64-linux",
        "x86_64-windows",
        "aarch64-linux",
        "freestanding",
    ];

    pub fn parse(name: &str) -> Option<BuildTarget> {
        Some(match name {
            "native" => BuildTarget::Native,
            "x86_64-linux" => BuildTarget::X86_64Linux,
            "x86_64-windows" => BuildTarget::X86_64Windows,
            "aarch64-linux" => BuildTarget::Aarch64Linux,
            "freestanding" => BuildTarget::Freestanding,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            BuildTarget::Native => "native",
            BuildTarget::X86_64Linux => "x86_64-linux",
            BuildTarget::X86_64Windows => "x86_64-windows",
            BuildTarget::Aarch64Linux => "aarch64-linux",
            BuildTarget::Freestanding => "freestanding",
        }
    }

    /// The operating system name used by `[target.<os>]` tables.
    pub fn os(self) -> &'static str {
        match self {
            BuildTarget::Native => crate::paths::host_os(),
            BuildTarget::X86_64Linux | BuildTarget::Aarch64Linux => "linux",
            BuildTarget::X86_64Windows => "windows",
            BuildTarget::Freestanding => "freestanding",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Build {
    /// As written in the manifest; see [`Manifest::entry_path`].
    pub entry: Option<String>,
    pub output: String,
    pub target: BuildTarget,
    pub cc: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitRef {
    DefaultBranch,
    Tag(String),
    Branch(String),
    Rev(String),
}

impl GitRef {
    /// `tag=v1.0.0`, `branch=main`, `rev=abc123`, or empty for the default branch.
    pub fn query(&self) -> String {
        match self {
            GitRef::DefaultBranch => String::new(),
            GitRef::Tag(t) => format!("tag={t}"),
            GitRef::Branch(b) => format!("branch={b}"),
            GitRef::Rev(r) => format!("rev={r}"),
        }
    }
}

impl fmt::Display for GitRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitRef::DefaultBranch => f.write_str("default branch"),
            GitRef::Tag(t) => write!(f, "tag {t}"),
            GitRef::Branch(b) => write!(f, "branch {b}"),
            GitRef::Rev(r) => write!(f, "rev {r}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DepSource {
    /// A registry by name (`srclib` unless `registry = "..."`).
    Registry(String),
    /// A path as written, relative to the manifest that declares it.
    Path(PathBuf),
    Git {
        url: String,
        reference: GitRef,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    pub name: String,
    /// Required for registry dependencies; for path and git dependencies an
    /// optional check against the dependency's own manifest version.
    pub req: Option<VersionReq>,
    pub source: DepSource,
    /// Where the dependency is declared, for diagnostics.
    pub pos: Pos,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    pub link: Vec<String>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    O0,
    O1,
    O2,
    O3,
    /// Optimize for size (`"s"`).
    Size,
    /// Optimize aggressively for size (`"z"`).
    MinSize,
}

impl fmt::Display for OptLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OptLevel::O0 => "0",
            OptLevel::O1 => "1",
            OptLevel::O2 => "2",
            OptLevel::O3 => "3",
            OptLevel::Size => "s",
            OptLevel::MinSize => "z",
        })
    }
}

/// A `[profile.<name>]` table as written: only the keys that were set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileSpec {
    pub inherits: Option<String>,
    pub optimization: Option<OptLevel>,
    pub debug: Option<bool>,
    pub contracts: Option<bool>,
    pub lto: Option<bool>,
    pub strip: Option<bool>,
}

/// A complete build profile (built-in defaults merged with the manifest).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub optimization: OptLevel,
    pub debug: bool,
    pub contracts: bool,
    pub lto: bool,
    pub strip: bool,
}

impl Profile {
    pub fn debug_defaults() -> Profile {
        Profile {
            name: "debug".into(),
            optimization: OptLevel::O0,
            debug: true,
            contracts: true,
            lto: false,
            strip: false,
        }
    }

    pub fn release_defaults() -> Profile {
        Profile {
            name: "release".into(),
            optimization: OptLevel::O3,
            debug: false,
            contracts: false,
            lto: true,
            strip: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub package: Package,
    pub build: Build,
    pub dependencies: Vec<Dependency>,
    pub dev_dependencies: Vec<Dependency>,
    pub targets: BTreeMap<String, Target>,
    pub profiles: BTreeMap<String, ProfileSpec>,
    /// The directory containing the manifest.
    pub dir: PathBuf,
    /// The manifest file itself.
    pub path: PathBuf,
}

impl Manifest {
    /// Finds the nearest `vanta.toml` in `start` or one of its parents and loads it.
    pub fn find(start: &Path) -> Result<Manifest, PkgError> {
        match find_manifest_path(start) {
            Some(path) => Manifest::load(&path),
            None => Err(PkgError::msg(format!(
                "could not find `{MANIFEST_FILE}` in `{}` or any parent directory",
                start.display()
            ))
            .with_help("create a project with `vanta new <name>` or `vanta init`")),
        }
    }

    pub fn load(path: &Path) -> Result<Manifest, PkgError> {
        let text = fs::read_to_string(path)
            .map_err(|e| PkgError::io(format!("cannot read `{}`", path.display()), e))?;
        let path = super::canonical(path).unwrap_or_else(|_| path.to_path_buf());
        Manifest::parse(&text, &path)
    }

    /// Parses manifest text; `path` is used for diagnostics and as the
    /// project location.
    pub fn parse(text: &str, path: &Path) -> Result<Manifest, PkgError> {
        let doc = toml::parse(text).map_err(|e| {
            let mut d = PkgDiagnostic::new(path, e.pos, e.message);
            d.help = e.help;
            PkgError::Diagnostics(vec![d])
        })?;
        let mut c = Checker {
            file: path.to_path_buf(),
            diags: Vec::new(),
        };
        let manifest = c.manifest(&doc.root, path);
        match manifest {
            Some(m) if c.diags.is_empty() => Ok(m),
            _ => Err(PkgError::Diagnostics(c.diags)),
        }
    }

    pub fn is_lib(&self) -> bool {
        match self.package.kind {
            Some(kind) => kind == PackageKind::Lib,
            None => {
                self.dir.join("src/lib.va").is_file() && !self.dir.join("src/main.va").is_file()
            }
        }
    }

    pub fn entry_path(&self) -> PathBuf {
        match &self.build.entry {
            Some(entry) => self.dir.join(entry),
            None if self.is_lib() => self.dir.join("src/lib.va"),
            None => self.dir.join("src/main.va"),
        }
    }

    pub fn output_dir(&self) -> PathBuf {
        self.dir.join(&self.build.output)
    }

    /// The named profile with defaults filled in; `None` for an unknown
    /// profile. `debug` and `release` always exist; a custom profile starts
    /// from the one it `inherits` (default `debug`).
    pub fn profile(&self, name: &str) -> Option<Profile> {
        let spec = self.profiles.get(name);
        let mut profile = match name {
            "debug" => Profile::debug_defaults(),
            "release" => Profile::release_defaults(),
            _ => {
                let spec = spec?;
                let base = spec.inherits.as_deref().unwrap_or("debug");
                let mut p = self.profile(base)?;
                p.name = name.to_string();
                p
            }
        };
        if let Some(spec) = spec {
            if let Some(o) = spec.optimization {
                profile.optimization = o;
            }
            profile.debug = spec.debug.unwrap_or(profile.debug);
            profile.contracts = spec.contracts.unwrap_or(profile.contracts);
            profile.lto = spec.lto.unwrap_or(profile.lto);
            profile.strip = spec.strip.unwrap_or(profile.strip);
        }
        Some(profile)
    }

    /// Native libraries to link for `os` (`[target.<os>] link`).
    pub fn link_libraries(&self, os: &str) -> &[String] {
        self.targets.get(os).map_or(&[], |t| &t.link)
    }

    /// Regular dependencies plus those of `[target.<os>.dependencies]`.
    pub fn dependencies_for(&self, os: &str) -> Vec<&Dependency> {
        let mut deps: Vec<&Dependency> = self.dependencies.iter().collect();
        if let Some(t) = self.targets.get(os) {
            deps.extend(t.dependencies.iter());
        }
        deps
    }
}

/// The path of the nearest `vanta.toml` at or above `start`.
pub fn find_manifest_path(start: &Path) -> Option<PathBuf> {
    let start = super::canonical(start).unwrap_or_else(|_| start.to_path_buf());
    start
        .ancestors()
        .map(|dir| dir.join(MANIFEST_FILE))
        .find(|p| p.is_file())
}

struct Checker {
    file: PathBuf,
    diags: Vec<PkgDiagnostic>,
}

const TOP_LEVEL: &[&str] = &[
    "package",
    "build",
    "dependencies",
    "dev-dependencies",
    "profile",
    "target",
];
const PACKAGE_KEYS: &[&str] = &[
    "name",
    "version",
    "description",
    "license",
    "authors",
    "repository",
    "kind",
];
const BUILD_KEYS: &[&str] = &["entry", "output", "target", "cc"];
const DEPENDENCY_KEYS: &[&str] = &["version", "path", "git", "tag", "branch", "rev", "registry"];
const PROFILE_KEYS: &[&str] = &[
    "inherits",
    "optimization",
    "debug",
    "contracts",
    "lto",
    "strip",
];
const TARGET_KEYS: &[&str] = &["link", "dependencies"];

impl Checker {
    fn error(&mut self, pos: Pos, message: impl Into<String>) {
        self.diags
            .push(PkgDiagnostic::new(&self.file, pos, message));
    }

    fn error_help(&mut self, pos: Pos, message: impl Into<String>, help: impl Into<String>) {
        self.diags
            .push(PkgDiagnostic::new(&self.file, pos, message).with_help(help));
    }

    fn unknown_keys(&mut self, table: &Table, known: &[&str], context: &str) {
        for e in &table.entries {
            if known.contains(&e.key.as_str()) {
                continue;
            }
            let what = if matches!(e.item.value, Value::Table(_)) && context.is_empty() {
                format!("unknown table `[{}]`", e.key)
            } else if context.is_empty() {
                format!("unknown key `{}`", e.key)
            } else {
                format!("unknown key `{}` in {context}", e.key)
            };
            let help = match did_you_mean(&e.key, known) {
                Some(s) => format!("did you mean `{s}`?"),
                None => format!(
                    "expected one of: {}",
                    known
                        .iter()
                        .map(|k| format!("`{k}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            self.error_help(e.key_pos, what, help);
        }
    }

    fn table<'t>(&mut self, parent: &'t Table, key: &str, context: &str) -> Option<&'t Table> {
        let item = parent.get(key)?;
        match &item.value {
            Value::Table(t) => Some(t),
            other => {
                self.error(
                    item.pos,
                    format!(
                        "`{key}`{context} must be a table, found {}",
                        other.type_name()
                    ),
                );
                None
            }
        }
    }

    fn string<'t>(&mut self, table: &'t Table, key: &str, context: &str) -> Option<(&'t str, Pos)> {
        let item = table.get(key)?;
        match &item.value {
            Value::String(s) => Some((s, item.pos)),
            other => {
                self.error_help(
                    item.pos,
                    format!(
                        "`{key}`{context} must be a string, found {}",
                        other.type_name()
                    ),
                    "quote the value: \"...\"",
                );
                None
            }
        }
    }

    fn boolean(&mut self, table: &Table, key: &str, context: &str) -> Option<bool> {
        let item = table.get(key)?;
        match item.value {
            Value::Boolean(b) => Some(b),
            ref other => {
                self.error_help(
                    item.pos,
                    format!(
                        "`{key}`{context} must be a boolean, found {}",
                        other.type_name()
                    ),
                    "use `true` or `false` (without quotes)",
                );
                None
            }
        }
    }

    fn string_array(&mut self, table: &Table, key: &str, context: &str) -> Vec<(String, Pos)> {
        let Some(item) = table.get(key) else {
            return Vec::new();
        };
        let Value::Array(array) = &item.value else {
            self.error_help(
                item.pos,
                format!(
                    "`{key}`{context} must be an array of strings, found {}",
                    item.value.type_name()
                ),
                format!("write `{key} = [\"...\"]`"),
            );
            return Vec::new();
        };
        let mut out = Vec::new();
        for element in &array.items {
            match &element.value {
                Value::String(s) => out.push((s.clone(), element.pos)),
                other => self.error(
                    element.pos,
                    format!(
                        "`{key}`{context} must contain only strings, found {}",
                        other.type_name()
                    ),
                ),
            }
        }
        out
    }

    fn manifest(&mut self, root: &Table, path: &Path) -> Option<Manifest> {
        self.unknown_keys(root, TOP_LEVEL, "");
        let package = match self.table(root, "package", "") {
            Some(t) => self.package(t),
            None => {
                if root.get("package").is_none() {
                    self.error_help(
                        Pos { line: 1, column: 1 },
                        "missing the [package] table",
                        "every manifest starts with [package] and its `name` and `version`",
                    );
                }
                None
            }
        };
        let build = match self.table(root, "build", "") {
            Some(t) => self.build(t),
            None => Build {
                entry: None,
                output: "build".into(),
                target: BuildTarget::Native,
                cc: None,
            },
        };
        let dependencies = match self.table(root, "dependencies", "") {
            Some(t) => self.dependencies(t, "[dependencies]"),
            None => Vec::new(),
        };
        let dev_dependencies = match self.table(root, "dev-dependencies", "") {
            Some(t) => self.dependencies(t, "[dev-dependencies]"),
            None => Vec::new(),
        };
        let profiles = match self.table(root, "profile", "") {
            Some(t) => self.profiles(t),
            None => BTreeMap::new(),
        };
        let targets = match self.table(root, "target", "") {
            Some(t) => self.targets(t),
            None => BTreeMap::new(),
        };
        // A package may appear in only one dependency table.
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        let mut tables: Vec<(&str, &Vec<Dependency>)> = vec![
            ("[dependencies]", &dependencies),
            ("[dev-dependencies]", &dev_dependencies),
        ];
        let target_names: Vec<String> = targets
            .keys()
            .map(|os| format!("[target.{os}.dependencies]"))
            .collect();
        for (name, t) in target_names.iter().zip(targets.values()) {
            tables.push((name, &t.dependencies));
        }
        let mut duplicates = Vec::new();
        for (table, deps) in &tables {
            for d in deps.iter() {
                if let Some(first) = seen.insert(&d.name, table) {
                    duplicates.push((d.pos, d.name.clone(), first.to_string(), table.to_string()));
                }
            }
        }
        for (pos, name, first, second) in duplicates {
            self.error_help(
                pos,
                format!("`{name}` is listed in both {first} and {second}"),
                "a package can be declared in only one dependency table",
            );
        }
        let package = package?;
        if let Some(d) = dependencies
            .iter()
            .chain(dev_dependencies.iter())
            .chain(targets.values().flat_map(|t| t.dependencies.iter()))
            .find(|d| d.name == package.name)
        {
            self.error(
                d.pos,
                format!("package `{}` cannot depend on itself", d.name),
            );
        }
        let dir = path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        Some(Manifest {
            package,
            build,
            dependencies,
            dev_dependencies,
            targets,
            profiles,
            dir,
            path: path.to_path_buf(),
        })
    }

    fn package(&mut self, t: &Table) -> Option<Package> {
        let ctx = " in [package]";
        self.unknown_keys(t, PACKAGE_KEYS, "[package]");
        let name = match self.string(t, "name", ctx) {
            Some((name, pos)) => match validate_name(name) {
                Ok(()) => Some(name.to_string()),
                Err(e) => {
                    self.error_help(
                        pos,
                        format!("invalid package name: {e}"),
                        "use something like \"my-package\"",
                    );
                    None
                }
            },
            None => {
                if t.get("name").is_none() {
                    self.error_help(
                        t.pos,
                        "[package] is missing `name`",
                        "add `name = \"my-package\"`",
                    );
                }
                None
            }
        };
        let version = match self.string(t, "version", ctx) {
            Some((v, pos)) => match Version::parse(v) {
                Ok(v) => Some(v),
                Err(e) => {
                    self.error_help(
                        pos,
                        format!("invalid package version: {e}"),
                        "versions look like \"0.1.0\"",
                    );
                    None
                }
            },
            None => {
                if t.get("version").is_none() {
                    self.error_help(
                        t.pos,
                        "[package] is missing `version`",
                        "add `version = \"0.1.0\"`",
                    );
                }
                None
            }
        };
        let description = self
            .string(t, "description", ctx)
            .map(|(s, _)| s.to_string());
        let license = self.string(t, "license", ctx).map(|(s, _)| s.to_string());
        let repository = self
            .string(t, "repository", ctx)
            .map(|(s, _)| s.to_string());
        let authors = self
            .string_array(t, "authors", ctx)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        let kind = match self.string(t, "kind", ctx) {
            Some(("bin", _)) => Some(PackageKind::Bin),
            Some(("lib", _)) => Some(PackageKind::Lib),
            Some((other, pos)) => {
                let help = match did_you_mean(other, &["bin", "lib"]) {
                    Some(s) => format!("did you mean \"{s}\"?"),
                    None => "use \"bin\" or \"lib\"".to_string(),
                };
                self.error_help(pos, format!("unknown package kind `{other}`"), help);
                None
            }
            None => None,
        };
        Some(Package {
            name: name?,
            version: version?,
            description,
            license,
            authors,
            repository,
            kind,
        })
    }

    fn build(&mut self, t: &Table) -> Build {
        let ctx = " in [build]";
        self.unknown_keys(t, BUILD_KEYS, "[build]");
        let entry = self.string(t, "entry", ctx).and_then(|(e, pos)| {
            if e.is_empty() {
                self.error(pos, "`entry` cannot be empty");
                return None;
            }
            if !e.ends_with(".va") {
                self.error_help(
                    pos,
                    format!("entry `{e}` is not a Vanta source file"),
                    "Vanta sources end in `.va`",
                );
            }
            Some(e.to_string())
        });
        let output = match self.string(t, "output", ctx) {
            Some((o, pos)) if o.is_empty() || Path::new(o).is_absolute() => {
                self.error_help(
                    pos,
                    "`output` must be a relative directory",
                    "the default is \"build\"",
                );
                "build".to_string()
            }
            Some((o, _)) => o.to_string(),
            None => "build".to_string(),
        };
        let target = match self.string(t, "target", ctx) {
            Some((name, pos)) => BuildTarget::parse(name).unwrap_or_else(|| {
                let help = match did_you_mean(name, BuildTarget::NAMES) {
                    Some(s) => format!("did you mean \"{s}\"?"),
                    None => format!("supported targets: {}", BuildTarget::NAMES.join(", ")),
                };
                self.error_help(pos, format!("unknown build target `{name}`"), help);
                BuildTarget::Native
            }),
            None => BuildTarget::Native,
        };
        let cc = self.string(t, "cc", ctx).map(|(s, _)| s.to_string());
        Build {
            entry,
            output,
            target,
            cc,
        }
    }

    fn dependencies(&mut self, t: &Table, context: &str) -> Vec<Dependency> {
        let mut out = Vec::new();
        for e in &t.entries {
            if let Err(msg) = validate_name(&e.key) {
                self.error(e.key_pos, format!("invalid dependency name: {msg}"));
                continue;
            }
            if let Some(d) = self.dependency(&e.key, e.key_pos, &e.item, context) {
                out.push(d);
            }
        }
        out
    }

    fn req(&mut self, text: &str, pos: Pos) -> Option<VersionReq> {
        match VersionReq::parse(text) {
            Ok(r) => Some(r),
            Err(e) => {
                self.error_help(
                    pos,
                    format!("invalid version requirement: {e}"),
                    "requirements look like \"0.1.0\", \"^1.2\", \"~1.2.3\" or \">=1.0, <2.0\"",
                );
                None
            }
        }
    }

    fn dependency(
        &mut self,
        name: &str,
        pos: Pos,
        item: &Item,
        context: &str,
    ) -> Option<Dependency> {
        let table = match &item.value {
            Value::String(req) => {
                let req = self.req(req, item.pos)?;
                return Some(Dependency {
                    name: name.to_string(),
                    req: Some(req),
                    source: DepSource::Registry("srclib".into()),
                    pos,
                });
            }
            Value::Table(t) => t,
            other => {
                self.error_help(
                    item.pos,
                    format!(
                        "dependency `{name}` must be a version string or a table, found {}",
                        other.type_name()
                    ),
                    format!("write `{name} = \"0.1.0\"` or `{name} = {{ path = \"../{name}\" }}`"),
                );
                return None;
            }
        };
        let ctx = format!(" of dependency `{name}`");
        self.unknown_keys(table, DEPENDENCY_KEYS, &format!("dependency `{name}`"));
        let req = match self.string(table, "version", &ctx) {
            Some((r, p)) => Some(self.req(r, p)?),
            None => None,
        };
        let path = self.string(table, "path", &ctx);
        let git = self.string(table, "git", &ctx);
        let registry = self.string(table, "registry", &ctx);
        let refs: Vec<(&str, &str, Pos)> = ["tag", "branch", "rev"]
            .into_iter()
            .filter_map(|k| self.string(table, k, &ctx).map(|(v, p)| (k, v, p)))
            .collect();
        let sources = [path.is_some(), git.is_some(), registry.is_some()]
            .iter()
            .filter(|b| **b)
            .count();
        if sources > 1 {
            self.error_help(
                pos,
                format!("dependency `{name}` in {context} names more than one source"),
                "use exactly one of `path`, `git` or `registry`",
            );
            return None;
        }
        if git.is_none()
            && let Some((key, _, p)) = refs.first()
        {
            self.error_help(
                *p,
                format!("`{key}` is only valid for git dependencies"),
                "add `git = \"<url>\"`",
            );
            return None;
        }
        if refs.len() > 1 {
            self.error_help(
                refs[1].2,
                format!(
                    "dependency `{name}` sets both `{}` and `{}`",
                    refs[0].0, refs[1].0
                ),
                "choose one of `tag`, `branch` or `rev`",
            );
            return None;
        }
        let source = if let Some((p, ppos)) = path {
            if p.is_empty() {
                self.error(ppos, "`path` cannot be empty");
                return None;
            }
            DepSource::Path(PathBuf::from(p))
        } else if let Some((url, upos)) = git {
            if let Err(e) = super::git::validate_url(url) {
                self.error_help(
                    upos,
                    format!("unsupported git URL: {e}"),
                    super::git::URL_HELP,
                );
                return None;
            }
            let reference = match refs.first() {
                None => GitRef::DefaultBranch,
                Some((kind, value, p)) => {
                    if let Err(e) = super::git::validate_ref(value) {
                        self.error(*p, format!("invalid `{kind}`: {e}"));
                        return None;
                    }
                    match *kind {
                        "tag" => GitRef::Tag(value.to_string()),
                        "branch" => GitRef::Branch(value.to_string()),
                        _ => GitRef::Rev(value.to_string()),
                    }
                }
            };
            DepSource::Git {
                url: url.to_string(),
                reference,
            }
        } else {
            let registry = match registry {
                Some((r, rpos)) => {
                    if let Err(e) = validate_identifier(r) {
                        self.error(rpos, format!("invalid registry name: {e}"));
                        return None;
                    }
                    r.to_string()
                }
                None => "srclib".to_string(),
            };
            if req.is_none() {
                self.error_help(
                    pos,
                    format!("registry dependency `{name}` needs a `version`"),
                    format!("write `{name} = {{ version = \"0.1.0\" }}`, or add a `path` or `git` source"),
                );
                return None;
            }
            DepSource::Registry(registry)
        };
        Some(Dependency {
            name: name.to_string(),
            req,
            source,
            pos,
        })
    }

    fn profiles(&mut self, t: &Table) -> BTreeMap<String, ProfileSpec> {
        let mut out = BTreeMap::new();
        for e in &t.entries {
            let name = &e.key;
            if let Err(msg) = validate_identifier(name) {
                self.error(e.key_pos, format!("invalid profile name: {msg}"));
                continue;
            }
            let Some(p) = self.table(t, name, " in [profile]") else {
                continue;
            };
            let ctx = format!(" in [profile.{name}]");
            self.unknown_keys(p, PROFILE_KEYS, &format!("[profile.{name}]"));
            let inherits = match self.string(p, "inherits", &ctx) {
                Some((base, pos)) => {
                    if matches!(name.as_str(), "debug" | "release") {
                        self.error(pos, format!("the built-in profile `{name}` cannot inherit"));
                    } else if !matches!(base, "debug" | "release") {
                        self.error_help(
                            pos,
                            format!("`inherits` must name a built-in profile, not `{base}`"),
                            "use \"debug\" or \"release\"",
                        );
                    }
                    Some(base.to_string())
                }
                None => None,
            };
            let optimization = p.get("optimization").and_then(|item| match &item.value {
                Value::Integer(0) => Some(OptLevel::O0),
                Value::Integer(1) => Some(OptLevel::O1),
                Value::Integer(2) => Some(OptLevel::O2),
                Value::Integer(3) => Some(OptLevel::O3),
                Value::String(s) if s == "s" => Some(OptLevel::Size),
                Value::String(s) if s == "z" => Some(OptLevel::MinSize),
                _ => {
                    self.error_help(
                        item.pos,
                        "`optimization` must be 0, 1, 2, 3, \"s\" or \"z\"",
                        "0 is no optimization, 3 is the most; \"s\" and \"z\" optimize for size",
                    );
                    None
                }
            });
            let spec = ProfileSpec {
                inherits,
                optimization,
                debug: self.boolean(p, "debug", &ctx),
                contracts: self.boolean(p, "contracts", &ctx),
                lto: self.boolean(p, "lto", &ctx),
                strip: self.boolean(p, "strip", &ctx),
            };
            out.insert(name.clone(), spec);
        }
        out
    }

    fn targets(&mut self, t: &Table) -> BTreeMap<String, Target> {
        let mut out = BTreeMap::new();
        for e in &t.entries {
            let os = &e.key;
            if !TARGET_OSES.contains(&os.as_str()) {
                let help = match did_you_mean(os, TARGET_OSES) {
                    Some(s) => format!("did you mean `{s}`?"),
                    None => format!("supported: {}", TARGET_OSES.join(", ")),
                };
                self.error_help(
                    e.key_pos,
                    format!("unknown target operating system `{os}`"),
                    help,
                );
                continue;
            }
            let Some(table) = self.table(t, os, " in [target]") else {
                continue;
            };
            let ctx = format!(" in [target.{os}]");
            self.unknown_keys(table, TARGET_KEYS, &format!("[target.{os}]"));
            let mut link = Vec::new();
            for (lib, pos) in self.string_array(table, "link", &ctx) {
                if lib.is_empty()
                    || lib.starts_with('-')
                    || lib.contains(|c: char| c.is_whitespace() || c == '/' || c == '\\')
                {
                    self.error_help(
                        pos,
                        format!("invalid native library name `{lib}`"),
                        "write the bare library name, such as \"pthread\" or \"kernel32\"",
                    );
                } else {
                    link.push(lib);
                }
            }
            let dependencies = match self.table(table, "dependencies", &ctx) {
                Some(d) => self.dependencies(d, &format!("[target.{os}.dependencies]")),
                None => Vec::new(),
            };
            out.insert(os.clone(), Target { link, dependencies });
        }
        out
    }
}

/// The minimal manifest written by `vanta new` and `vanta init`.
pub fn template(name: &str, lib: bool) -> String {
    let (description, entry) = if lib {
        ("A Vanta library", "src/lib.va")
    } else {
        ("A Vanta application", "src/main.va")
    };
    format!(
        "[package]\nname = {}\nversion = \"0.1.0\"\ndescription = \"{description}\"\n\n[build]\nentry = \"{entry}\"\n\n[dependencies]\n",
        toml::format_string(name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Manifest, PkgError> {
        Manifest::parse(text, Path::new("/project/vanta.toml"))
    }

    fn errors(text: &str) -> Vec<PkgDiagnostic> {
        match parse(text) {
            Err(PkgError::Diagnostics(d)) => d,
            other => panic!("expected diagnostics, got {other:?}"),
        }
    }

    #[test]
    fn full_manifest() {
        let m = parse(
            r#"
[package]
name = "example"
version = "0.1.0"
description = "A Vanta application"
license = "MIT"
authors = ["Ada"]
kind = "bin"

[build]
entry = "src/app.va"
target = "x86_64-linux"

[dependencies]
vector = "0.1.0"
matrix = { version = "^0.2", registry = "corp" }
local = { path = "../local" }
remote = { git = "https://example.com/x/remote", tag = "v1.0.0" }

[dev-dependencies]
check = { path = "../check" }

[profile.release]
lto = false

[profile.small]
inherits = "release"
optimization = "z"

[target.linux]
link = ["pthread"]
[target.linux.dependencies]
epoll = { path = "../epoll" }
"#,
        )
        .unwrap();
        assert_eq!(m.package.name, "example");
        assert_eq!(m.package.version, Version::new(0, 1, 0));
        assert_eq!(m.entry_path(), PathBuf::from("/project/src/app.va"));
        assert_eq!(m.build.target, BuildTarget::X86_64Linux);
        assert_eq!(m.dependencies.len(), 4);
        assert_eq!(
            m.dependencies[0].source,
            DepSource::Registry("srclib".into())
        );
        assert_eq!(
            m.dependencies[0].req.as_ref().unwrap().to_string(),
            "^0.1.0"
        );
        assert_eq!(m.dependencies[1].source, DepSource::Registry("corp".into()));
        assert_eq!(m.dependencies[2].source, DepSource::Path("../local".into()));
        assert_eq!(
            m.dependencies[3].source,
            DepSource::Git {
                url: "https://example.com/x/remote".into(),
                reference: GitRef::Tag("v1.0.0".into())
            }
        );
        assert_eq!(m.dev_dependencies.len(), 1);
        assert_eq!(m.link_libraries("linux"), ["pthread".to_string()]);
        assert_eq!(m.dependencies_for("linux").len(), 5);
        assert_eq!(m.dependencies_for("windows").len(), 4);
        let release = m.profile("release").unwrap();
        assert!(!release.lto && release.strip && release.optimization == OptLevel::O3);
        let small = m.profile("small").unwrap();
        assert_eq!(small.optimization, OptLevel::MinSize);
        assert!(small.strip && !small.debug);
        assert_eq!(m.profile("debug").unwrap(), Profile::debug_defaults());
        assert!(m.profile("missing").is_none());
    }

    #[test]
    fn did_you_mean_for_typos() {
        let d = errors("[package]\nname = \"x\"\nverison = \"0.1.0\"\n");
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!(d[0].message, "unknown key `verison` in [package]");
        assert_eq!((d[0].line, d[0].column), (3, 1));
        assert_eq!(d[0].help.as_deref(), Some("did you mean `version`?"));
        assert_eq!(d[1].message, "[package] is missing `version`");

        let d = errors("[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependecies]\n");
        assert_eq!(d[0].message, "unknown table `[dependecies]`");
        assert_eq!(d[0].help.as_deref(), Some("did you mean `dependencies`?"));

        let d = errors(
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = { path = \"../a\", verion = \"1\" }\n",
        );
        assert_eq!(d[0].message, "unknown key `verion` in dependency `a`");
        assert_eq!((d[0].line, d[0].column), (5, 22));

        let d = errors("[package]\nname = \"x\"\nversion = \"0.1.0\"\n[target.linuz]\n");
        assert_eq!(d[0].help.as_deref(), Some("did you mean `linux`?"));

        let d = errors(
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[build]\ntarget = \"x86_64-linx\"\n",
        );
        assert_eq!(d[0].help.as_deref(), Some("did you mean \"x86_64-linux\"?"));
    }

    #[test]
    fn type_and_value_errors() {
        let cases: &[(&str, &str, (usize, usize))] = &[
            (
                "[package]\nname = 5\nversion = \"0.1.0\"\n",
                "`name` in [package] must be a string, found an integer",
                (2, 8),
            ),
            (
                "[package]\nname = \"Bad\"\nversion = \"0.1.0\"\n",
                "invalid package name",
                (2, 8),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"1.0\"\n",
                "invalid package version",
                (3, 11),
            ),
            ("name = \"x\"\n", "unknown key `name`", (1, 1)),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = { tag = \"v1\" }\n",
                "`tag` is only valid for git dependencies",
                (5, 13),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = { registry = \"corp\" }\n",
                "needs a `version`",
                (5, 1),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = { path = \"a\", git = \"https://x/y\" }\n",
                "more than one source",
                (5, 1),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = { git = \"ext::sh -c evil\" }\n",
                "unsupported git URL",
                (5, 13),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = \"^x\"\n",
                "invalid version requirement",
                (5, 5),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[profile.release]\noptimization = 4\n",
                "`optimization` must be",
                (5, 16),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[profile.release]\ndebug = \"yes\"\n",
                "must be a boolean",
                (5, 9),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\nx = { path = \"../x\" }\n",
                "cannot depend on itself",
                (5, 1),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[dependencies]\na = \"1\"\n[dev-dependencies]\na = \"1\"\n",
                "listed in both",
                (7, 1),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[target.linux]\nlink = [\"-lfoo\"]\n",
                "invalid native library",
                (5, 9),
            ),
            (
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[package]\n",
                "defined more than once",
                (4, 1),
            ),
        ];
        for (text, message, (line, column)) in cases {
            let d = errors(text);
            assert!(d[0].message.contains(message), "{text}: {:?}", d[0]);
            assert_eq!(
                (d[0].line, d[0].column),
                (*line, *column),
                "{text}: {:?}",
                d[0]
            );
        }
    }

    #[test]
    fn templates_are_valid() {
        let m = parse(&template("hello-world", false)).unwrap();
        assert_eq!(m.package.name, "hello-world");
        assert_eq!(m.entry_path(), PathBuf::from("/project/src/main.va"));
        let m = parse(&template("lib", true)).unwrap();
        assert_eq!(m.build.entry.as_deref(), Some("src/lib.va"));
    }

    #[test]
    fn rendering() {
        let d = errors("[package]\nname = \"x\"\nverison = \"0.1.0\"\n");
        let text = d[0].render_with_source(
            &crate::term::Term::plain(),
            Some("[package]\nname = \"x\"\nverison = \"0.1.0\"\n"),
        );
        assert_eq!(
            text,
            "error: unknown key `verison` in [package]\n --> /project/vanta.toml:3:1\n  |\n3 | verison = \"0.1.0\"\n  | ^^^^^^^\n  = help: did you mean `version`?\n"
        );
    }
}
