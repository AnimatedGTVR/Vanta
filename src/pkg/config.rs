//! User configuration (`<vanta home>/config.toml`) and setting precedence.
//!
//! ```toml
//! [build]
//! jobs = 6                  # parallel compile jobs
//! cc = "clang"              # C compiler used by the C backend
//!
//! [registries.corp]
//! index = "https://git.example.com/vanta-index.git"   # git URL or directory
//!
//! [net]
//! offline = false
//!
//! [cache]
//! dir = "/var/cache/vanta"  # default: <vanta home>/cache
//! ```
//!
//! # Precedence
//!
//! Each setting is taken from the first of these that provides it
//! ([`precedence`] returns this list):
//!
//! 1. a command-line flag (`--offline`, `--jobs`, `--cc`),
//! 2. an environment variable (`VANTA_OFFLINE`, `VANTA_JOBS`, `VANTA_CC`),
//! 3. the project's `vanta.toml` (only `[build] cc`),
//! 4. the user's `config.toml`,
//! 5. the built-in default (online; jobs = available CPUs; `cc` on Unix-like
//!    systems and `clang` on Windows).
//!
//! The Vanta home is `$VANTA_HOME`, else `~/.vanta` (see [`crate::paths`]).
//! Relative paths in `config.toml` are relative to the file's directory.

use std::collections::BTreeMap;
use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::manifest::Manifest;
use super::toml::{self, Table, Value};
use super::{PkgDiagnostic, PkgError, did_you_mean, validate_identifier};

/// Where a setting's value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Flag,
    Env,
    Project,
    User,
    Default,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Origin::Flag => "command-line flag",
            Origin::Env => "environment variable",
            Origin::Project => "project vanta.toml",
            Origin::User => "user config.toml",
            Origin::Default => "built-in default",
        })
    }
}

/// Setting sources from highest to lowest priority.
pub fn precedence() -> &'static [Origin] {
    &[
        Origin::Flag,
        Origin::Env,
        Origin::Project,
        Origin::User,
        Origin::Default,
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryConfig {
    pub name: String,
    /// A git URL or a directory (made absolute relative to config.toml).
    pub index: String,
}

/// The parsed `config.toml`; every field is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserConfig {
    pub path: PathBuf,
    pub jobs: Option<usize>,
    pub cc: Option<String>,
    pub offline: Option<bool>,
    pub cache_dir: Option<PathBuf>,
    pub registries: BTreeMap<String, RegistryConfig>,
}

pub fn config_path() -> PathBuf {
    crate::paths::vanta_home().join("config.toml")
}

impl UserConfig {
    /// Loads `<vanta home>/config.toml`; a missing file is an empty config.
    pub fn load() -> Result<UserConfig, PkgError> {
        let path = config_path();
        match fs::read_to_string(&path) {
            Ok(text) => UserConfig::parse(&text, &path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(UserConfig {
                path,
                ..UserConfig::default()
            }),
            Err(e) => Err(PkgError::io(format!("cannot read `{}`", path.display()), e)),
        }
    }

    pub fn parse(text: &str, path: &Path) -> Result<UserConfig, PkgError> {
        let doc = toml::parse(text).map_err(|e| {
            let mut d = PkgDiagnostic::new(path, e.pos, e.message);
            d.help = e.help;
            PkgError::Diagnostics(vec![d])
        })?;
        let base = path.parent().unwrap_or(Path::new("."));
        let mut diags = Vec::new();
        let mut config = UserConfig {
            path: path.to_path_buf(),
            ..UserConfig::default()
        };
        let mut err = |pos: toml::Pos, msg: String, help: Option<String>| {
            let mut d = PkgDiagnostic::new(path, pos, msg);
            d.help = help;
            diags.push(d);
        };
        let root = &doc.root;
        check_keys(root, &["build", "registries", "net", "cache"], "", &mut err);
        let section =
            |key: &str, err: &mut dyn FnMut(toml::Pos, String, Option<String>)| -> Option<Table> {
                let item = root.get(key)?;
                match &item.value {
                    Value::Table(t) => Some(t.clone()),
                    other => {
                        err(
                            item.pos,
                            format!("`{key}` must be a table, found {}", other.type_name()),
                            None,
                        );
                        None
                    }
                }
            };
        if let Some(build) = section("build", &mut err) {
            check_keys(&build, &["jobs", "cc"], "[build]", &mut err);
            if let Some(item) = build.get("jobs") {
                match item.as_integer() {
                    Some(n) if n > 0 && n <= 4096 => config.jobs = Some(n as usize),
                    _ => err(
                        item.pos,
                        "`jobs` must be a positive integer".into(),
                        Some("for example `jobs = 6`".into()),
                    ),
                }
            }
            if let Some(item) = build.get("cc") {
                match item.as_str() {
                    Some(s) if !s.is_empty() => config.cc = Some(s.to_string()),
                    _ => err(
                        item.pos,
                        "`cc` must be a non-empty string".into(),
                        Some("for example `cc = \"clang\"`".into()),
                    ),
                }
            }
        }
        if let Some(net) = section("net", &mut err) {
            check_keys(&net, &["offline"], "[net]", &mut err);
            if let Some(item) = net.get("offline") {
                match item.as_bool() {
                    Some(b) => config.offline = Some(b),
                    None => err(item.pos, "`offline` must be `true` or `false`".into(), None),
                }
            }
        }
        if let Some(cache) = section("cache", &mut err) {
            check_keys(&cache, &["dir"], "[cache]", &mut err);
            if let Some(item) = cache.get("dir") {
                match item.as_str() {
                    Some(s) if !s.is_empty() => config.cache_dir = Some(base.join(s)),
                    _ => err(item.pos, "`dir` must be a non-empty string".into(), None),
                }
            }
        }
        if let Some(registries) = section("registries", &mut err) {
            for e in &registries.entries {
                if let Err(msg) = validate_identifier(&e.key) {
                    err(e.key_pos, format!("invalid registry name: {msg}"), None);
                    continue;
                }
                if e.key == "srclib" {
                    err(
                        e.key_pos,
                        "`srclib` is the built-in source library and cannot be redefined".into(),
                        Some("choose another registry name".into()),
                    );
                    continue;
                }
                let Some(t) = e.item.as_table() else {
                    err(
                        e.item.pos,
                        format!("[registries.{}] must be a table", e.key),
                        Some("write `[registries.<name>]` with `index = \"...\"`".into()),
                    );
                    continue;
                };
                check_keys(t, &["index"], &format!("[registries.{}]", e.key), &mut err);
                match t.get("index").map(|i| (i.as_str(), i.pos)) {
                    Some((Some(index), pos)) => {
                        let index = if super::git::is_remote(index) {
                            if let Err(msg) = super::git::validate_url(index) {
                                err(
                                    pos,
                                    format!("unsupported registry URL: {msg}"),
                                    Some(super::git::URL_HELP.into()),
                                );
                                continue;
                            }
                            index.to_string()
                        } else {
                            base.join(index).to_string_lossy().into_owned()
                        };
                        config.registries.insert(
                            e.key.clone(),
                            RegistryConfig {
                                name: e.key.clone(),
                                index,
                            },
                        );
                    }
                    Some((None, pos)) => err(pos, "`index` must be a string".into(), None),
                    None => err(
                        t.pos,
                        format!("[registries.{}] is missing `index`", e.key),
                        Some("add `index = \"<git URL or directory>\"`".into()),
                    ),
                }
            }
        }
        if diags.is_empty() {
            Ok(config)
        } else {
            Err(PkgError::Diagnostics(diags))
        }
    }
}

fn check_keys(
    table: &Table,
    known: &[&str],
    context: &str,
    err: &mut dyn FnMut(toml::Pos, String, Option<String>),
) {
    for e in &table.entries {
        if known.contains(&e.key.as_str()) {
            continue;
        }
        let message = if context.is_empty() {
            format!("unknown section `{}`", e.key)
        } else {
            format!("unknown key `{}` in {context}", e.key)
        };
        let help = match did_you_mean(&e.key, known) {
            Some(s) => format!("did you mean `{s}`?"),
            None => format!("expected one of: {}", known.join(", ")),
        };
        err(e.key_pos, message, Some(help));
    }
}

/// A resolved setting and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting<T> {
    pub value: T,
    pub origin: Origin,
}

/// Values given on the command line.
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    pub offline: Option<bool>,
    pub jobs: Option<usize>,
    pub cc: Option<String>,
}

/// The effective settings after applying [`precedence`].
#[derive(Clone, Debug)]
pub struct Settings {
    pub offline: Setting<bool>,
    pub jobs: Setting<usize>,
    pub cc: Setting<String>,
    pub cache_dir: PathBuf,
    pub user: UserConfig,
}

fn parse_bool(var: &str, value: &str) -> Result<bool, PkgError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "" | "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(PkgError::msg(format!(
            "`{var}` must be true or false, not `{value}`"
        ))),
    }
}

impl Settings {
    pub fn resolve(
        overrides: &Overrides,
        manifest: Option<&Manifest>,
    ) -> Result<Settings, PkgError> {
        let user = UserConfig::load()?;
        Settings::resolve_with(overrides, manifest, user, |k| env::var(k).ok())
    }

    /// [`Settings::resolve`] with an explicit config and environment, for tests.
    pub fn resolve_with(
        overrides: &Overrides,
        manifest: Option<&Manifest>,
        user: UserConfig,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Settings, PkgError> {
        let offline = if let Some(v) = overrides.offline.filter(|v| *v) {
            Setting {
                value: v,
                origin: Origin::Flag,
            }
        } else if let Some(v) = env("VANTA_OFFLINE") {
            Setting {
                value: parse_bool("VANTA_OFFLINE", &v)?,
                origin: Origin::Env,
            }
        } else if let Some(v) = user.offline {
            Setting {
                value: v,
                origin: Origin::User,
            }
        } else {
            Setting {
                value: false,
                origin: Origin::Default,
            }
        };
        let jobs = if let Some(j) = overrides.jobs {
            Setting {
                value: j,
                origin: Origin::Flag,
            }
        } else if let Some(v) = env("VANTA_JOBS").filter(|v| !v.is_empty()) {
            match v.trim().parse::<usize>() {
                Ok(n) if n > 0 => Setting {
                    value: n,
                    origin: Origin::Env,
                },
                _ => {
                    return Err(PkgError::msg(format!(
                        "`VANTA_JOBS` must be a positive integer, not `{v}`"
                    )));
                }
            }
        } else if let Some(j) = user.jobs {
            Setting {
                value: j,
                origin: Origin::User,
            }
        } else {
            Setting {
                value: std::thread::available_parallelism().map_or(1, |n| n.get()),
                origin: Origin::Default,
            }
        };
        let cc = if let Some(c) = overrides.cc.clone() {
            Setting {
                value: c,
                origin: Origin::Flag,
            }
        } else if let Some(c) = env("VANTA_CC").filter(|v| !v.is_empty()) {
            Setting {
                value: c,
                origin: Origin::Env,
            }
        } else if let Some(c) = manifest.and_then(|m| m.build.cc.clone()) {
            Setting {
                value: c,
                origin: Origin::Project,
            }
        } else if let Some(c) = user.cc.clone() {
            Setting {
                value: c,
                origin: Origin::User,
            }
        } else {
            Setting {
                value: if cfg!(windows) { "clang" } else { "cc" }.to_string(),
                origin: Origin::Default,
            }
        };
        let cache_dir = user
            .cache_dir
            .clone()
            .unwrap_or_else(|| crate::paths::vanta_home().join("cache"));
        Ok(Settings {
            offline,
            jobs,
            cc,
            cache_dir,
            user,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config() {
        let c = UserConfig::parse(
            "[build]\njobs = 6\ncc = \"clang\"\n[registries.corp]\nindex = \"https://git.example.com/index.git\"\n[registries.local]\nindex = \"reg\"\n[net]\noffline = true\n[cache]\ndir = \"c\"\n",
            Path::new("/home/u/.vanta/config.toml"),
        )
        .unwrap();
        assert_eq!(c.jobs, Some(6));
        assert_eq!(c.cc.as_deref(), Some("clang"));
        assert_eq!(c.offline, Some(true));
        assert_eq!(c.cache_dir, Some(PathBuf::from("/home/u/.vanta/c")));
        assert_eq!(
            c.registries["corp"].index,
            "https://git.example.com/index.git"
        );
        assert_eq!(c.registries["local"].index, "/home/u/.vanta/reg");
    }

    #[test]
    fn config_errors() {
        let e = UserConfig::parse("[biuld]\n", Path::new("/c.toml")).unwrap_err();
        assert!(e.to_string().contains("did you mean `build`"), "{e}");
        let e = UserConfig::parse("[registries.srclib]\nindex = \"x\"\n", Path::new("/c.toml"))
            .unwrap_err();
        assert!(e.to_string().contains("built-in"), "{e}");
        let e = UserConfig::parse("[build]\njobs = 0\n", Path::new("/c.toml")).unwrap_err();
        assert!(e.to_string().contains("positive"), "{e}");
    }

    #[test]
    fn precedence_order() {
        let user = UserConfig {
            jobs: Some(3),
            cc: Some("gcc".into()),
            offline: Some(false),
            ..UserConfig::default()
        };
        let manifest = Manifest::parse(
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\n[build]\ncc = \"tcc\"\n",
            Path::new("/p/vanta.toml"),
        )
        .unwrap();
        let none = |_: &str| None;
        let s = Settings::resolve_with(&Overrides::default(), Some(&manifest), user.clone(), none)
            .unwrap();
        assert_eq!(
            s.cc,
            Setting {
                value: "tcc".into(),
                origin: Origin::Project
            }
        );
        assert_eq!(
            s.jobs,
            Setting {
                value: 3,
                origin: Origin::User
            }
        );
        assert_eq!(s.offline.origin, Origin::User);
        let env = |k: &str| match k {
            "VANTA_CC" => Some("zig cc".to_string()),
            "VANTA_OFFLINE" => Some("1".to_string()),
            _ => None,
        };
        let s = Settings::resolve_with(&Overrides::default(), Some(&manifest), user.clone(), env)
            .unwrap();
        assert_eq!(s.cc.origin, Origin::Env);
        assert!(s.offline.value);
        let flags = Overrides {
            cc: Some("clang".into()),
            jobs: Some(1),
            offline: Some(true),
        };
        let s = Settings::resolve_with(&flags, Some(&manifest), user, env).unwrap();
        assert_eq!(
            s.cc,
            Setting {
                value: "clang".into(),
                origin: Origin::Flag
            }
        );
        assert_eq!(s.jobs.origin, Origin::Flag);
        assert_eq!(s.offline.origin, Origin::Flag);
        assert_eq!(precedence()[0], Origin::Flag);
        assert_eq!(precedence()[4], Origin::Default);
    }
}
