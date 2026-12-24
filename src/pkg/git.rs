//! Git sources, fetched with the `git` command-line tool.
//!
//! Git is always run directly (never through a shell) with prompts disabled
//! and transports limited to `https`, `ssh` and `file` (`GIT_ALLOW_PROTOCOL`),
//! so a repository cannot redirect to `ext::` helpers or other transports.
//!
//! Cache layout under `<cache>/git/`:
//!
//! ```text
//! db/<first 16 hex digits of sha256(url)>/     bare clone, shared by all revisions
//! checkouts/<name>-<first 12 digits of commit>/  one extracted commit
//! ```
//!
//! A commit is extracted with `git --git-dir=<db> --work-tree=<dir> checkout
//! <commit> -- .` into a temporary directory, using a private index file, and
//! renamed into place once complete, so a checkout directory that exists is
//! always whole. Before extraction the tree is listed and rejected if it holds
//! symbolic links, submodules or paths that would escape the package root.
//! With `--offline` only the cache is used.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::manifest::GitRef;
use super::{PkgError, redact_url, sha256};
use crate::term::{Term, Tone};

pub const URL_HELP: &str = "use an https://, ssh://, git@host:path or file:// URL, or a local path";

/// Checks a git URL before anything is run: only https, ssh (including the
/// `user@host:path` form), file URLs and local paths are allowed.
pub fn validate_url(url: &str) -> Result<(), String> {
    if url.is_empty() {
        return Err("the URL is empty".into());
    }
    if url.starts_with('-') {
        return Err(format!("`{}` starts with `-`", redact_url(url)));
    }
    if url.contains("::") {
        return Err("git transport helpers (such as `ext::`) are not allowed".into());
    }
    if url.chars().any(char::is_control) {
        return Err("URLs cannot contain control characters".into());
    }
    if (url.contains("://") || is_scp_like(url)) && url.chars().any(char::is_whitespace) {
        return Err("URLs cannot contain spaces".into());
    }
    if let Some(i) = url.find("://") {
        let scheme = url[..i].to_ascii_lowercase();
        return match scheme.as_str() {
            "https" | "ssh" | "file" => Ok(()),
            "http" => Err("plain http:// is not allowed; use https://".into()),
            "git" => Err(
                "the unauthenticated git:// protocol is not allowed; use https:// or ssh://".into(),
            ),
            other => Err(format!("the `{other}://` scheme is not allowed")),
        };
    }
    if is_scp_like(url) {
        return Ok(());
    }
    if let Some(colon) = url.find(':') {
        let drive_letter = colon == 1 && url.as_bytes()[0].is_ascii_alphabetic();
        if !drive_letter {
            return Err(format!(
                "`{}` is neither a URL nor a local path",
                redact_url(url)
            ));
        }
    }
    Ok(())
}

/// `user@host:path`, the scp-like form of an ssh address.
fn is_scp_like(url: &str) -> bool {
    match (url.find('@'), url.find(':')) {
        (Some(at), Some(colon)) => at > 0 && colon > at + 1 && !url[..colon].contains('/'),
        _ => false,
    }
}

/// Whether `s` names a remote repository rather than a local directory.
pub fn is_remote(s: &str) -> bool {
    s.contains("://") || is_scp_like(s)
}

/// Checks a tag, branch or revision name.
pub fn validate_ref(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("it is empty".into());
    }
    if name.starts_with('-') || name.starts_with('/') {
        return Err(format!("`{name}` cannot start with `{}`", &name[..1]));
    }
    if name.contains("..")
        || name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c))
    {
        return Err(format!("`{name}` is not a valid git reference name"));
    }
    Ok(())
}

/// A git command with a safe environment: no prompts, limited transports and
/// no repository settings inherited from the caller's environment.
pub(crate) fn git() -> Command {
    let mut c = Command::new("git");
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null());
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CEILING_DIRECTORIES",
    ] {
        c.env_remove(var);
    }
    c
}

fn run(mut cmd: Command, url: &str) -> Result<String, PkgError> {
    let output = match cmd.output() {
        Ok(o) => o,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Err(PkgError::msg(
                "git dependencies need the `git` command, which was not found",
            )
            .with_help("install git and make sure it is on your PATH"));
        }
        Err(e) => return Err(PkgError::io("cannot run git", e)),
    };
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("hint:"))
        .collect();
    let detail = detail.join("; ").replace(url, &redact_url(url));
    Err(PkgError::msg(format!(
        "git failed for {}: {}",
        redact_url(url),
        if detail.is_empty() {
            "unknown error".to_string()
        } else {
            detail
        }
    )))
}

/// The local git cache.
pub struct GitCache {
    root: PathBuf,
    offline: bool,
    /// URLs already fetched during this run.
    fetched: HashSet<String>,
}

impl GitCache {
    pub fn new(cache_dir: &Path, offline: bool) -> GitCache {
        GitCache {
            root: cache_dir.join("git"),
            offline,
            fetched: HashSet::new(),
        }
    }

    pub fn db_path(&self, url: &str) -> PathBuf {
        let hash = sha256::hex_digest(url.as_bytes());
        self.root.join("db").join(&hash[..16])
    }

    pub fn checkout_path(&self, name: &str, commit: &str) -> PathBuf {
        let short = &commit[..commit.len().min(12)];
        self.root.join("checkouts").join(format!("{name}-{short}"))
    }

    fn rev_parse(db: &Path, spec: &str) -> Option<String> {
        let mut c = git();
        c.arg("--git-dir")
            .arg(db)
            .args(["rev-parse", "--verify", "--quiet", "--end-of-options"]);
        c.arg(format!("{spec}^{{commit}}"));
        let out = c.stderr(Stdio::null()).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(id)
    }

    fn clone(&mut self, url: &str, db: &Path, label: &str, term: &Term) -> Result<(), PkgError> {
        term.status(Tone::Accent, "Downloading", label);
        let parent = db.parent().expect("db has a parent");
        fs::create_dir_all(parent)
            .map_err(|e| PkgError::io(format!("cannot create `{}`", parent.display()), e))?;
        let tmp = parent.join(format!(
            ".tmp-{}-{}",
            db.file_name().and_then(OsStr::to_str).unwrap_or("db"),
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let mut c = git();
        c.args(["clone", "--bare", "--quiet", "--"])
            .arg(url)
            .arg(&tmp);
        if let Err(e) = run(c, url) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, db) {
            let _ = fs::remove_dir_all(&tmp);
            if !db.join("HEAD").exists() {
                return Err(PkgError::io(format!("cannot create `{}`", db.display()), e));
            }
        }
        self.fetched.insert(url.to_string());
        Ok(())
    }

    /// Updates the bare clone: all branches and tags, or one revision by id.
    fn fetch(
        &mut self,
        url: &str,
        db: &Path,
        revision: Option<&str>,
        label: &str,
        term: &Term,
    ) -> Result<(), PkgError> {
        term.status(Tone::Accent, "Fetching", label);
        let mut c = git();
        c.arg("--git-dir")
            .arg(db)
            .args(["fetch", "--quiet", "--force", "--"])
            .arg(url);
        match revision {
            Some(rev) => c.arg(rev),
            None => c.args(["+refs/heads/*:refs/heads/*", "+refs/tags/*:refs/tags/*"]),
        };
        run(c, url)?;
        self.fetched.insert(url.to_string());
        Ok(())
    }

    /// Resolves `reference` in the repository at `url` to a full commit id.
    ///
    /// A `locked` commit that is already cached is returned without touching
    /// the network. Otherwise the repository is cloned or fetched (once per
    /// run) unless offline.
    pub fn resolve(
        &mut self,
        url: &str,
        reference: &GitRef,
        locked: Option<&str>,
        label: &str,
        term: &Term,
    ) -> Result<String, PkgError> {
        let db = self.db_path(url);
        let cached = db.join("HEAD").exists();
        if let Some(commit) = locked
            && cached
            && Self::rev_parse(&db, commit).as_deref() == Some(commit)
        {
            return Ok(commit.to_string());
        }
        if !cached {
            if self.offline {
                return Err(PkgError::msg(format!(
                    "`{label}` is not in the git cache and the network is disabled (offline)"
                ))
                .with_help("run the command once without `--offline` to fetch it"));
            }
            self.clone(url, &db, label, term)?;
        } else if !self.offline && !self.fetched.contains(url) {
            let rev_known =
                matches!(reference, GitRef::Rev(r) if Self::rev_parse(&db, r).is_some());
            if !rev_known {
                self.fetch(url, &db, None, label, term)?;
            }
        }
        if let Some(commit) = locked
            && Self::rev_parse(&db, commit).as_deref() == Some(commit)
        {
            return Ok(commit.to_string());
        }
        let spec = match reference {
            GitRef::Tag(t) => format!("refs/tags/{t}"),
            GitRef::Branch(b) => format!("refs/heads/{b}"),
            GitRef::Rev(r) => r.clone(),
            GitRef::DefaultBranch => "HEAD".to_string(),
        };
        if let Some(id) = Self::rev_parse(&db, &spec) {
            return Ok(id);
        }
        if let GitRef::Rev(r) = reference
            && !self.offline
        {
            // Commits not reachable from a branch or tag can be fetched by id.
            if self.fetch(url, &db, Some(r), label, term).is_ok()
                && let Some(id) = Self::rev_parse(&db, r)
            {
                return Ok(id);
            }
        }
        let mut err = PkgError::msg(format!("{reference} was not found in {}", redact_url(url)));
        if self.offline {
            err = err.with_help("the cached copy may be out of date; run without `--offline`");
        }
        Err(err)
    }

    /// Extracts `commit` into its checkout directory (once) and returns it.
    pub fn checkout(&self, url: &str, commit: &str, name: &str) -> Result<PathBuf, PkgError> {
        let dest = self.checkout_path(name, commit);
        if dest.is_dir() {
            return Ok(dest);
        }
        let db = self.db_path(url);
        let mut ls = git();
        ls.arg("--git-dir")
            .arg(&db)
            .args(["ls-tree", "-r", "-z", "--full-tree", commit]);
        let listing = run(ls, url)?;
        for entry in listing.split('\0').filter(|e| !e.is_empty()) {
            let (meta, path) = entry.split_once('\t').unwrap_or((entry, ""));
            let mode = meta.split(' ').next().unwrap_or("");
            if mode == "120000" {
                return Err(PkgError::msg(format!(
                    "package `{name}` contains a symbolic link (`{path}`); packages may not contain links"
                )));
            }
            if mode == "160000" {
                return Err(PkgError::msg(format!(
                    "package `{name}` contains a git submodule (`{path}`), which Vanta does not fetch"
                )));
            }
            let escapes = path.starts_with('/')
                || path.contains('\\')
                || path.split('/').any(|c| {
                    c == ".." || c == "." || c.is_empty() || c.eq_ignore_ascii_case(".git")
                });
            if escapes {
                return Err(PkgError::msg(format!(
                    "package `{name}` contains an unsafe path `{path}`"
                )));
            }
        }
        let parent = dest.parent().expect("checkout has a parent");
        fs::create_dir_all(parent)
            .map_err(|e| PkgError::io(format!("cannot create `{}`", parent.display()), e))?;
        let tag = format!(
            "{}-{}",
            dest.file_name().and_then(OsStr::to_str).unwrap_or("x"),
            std::process::id()
        );
        let tmp = parent.join(format!(".tmp-{tag}"));
        let index = parent.join(format!(".index-{tag}"));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)
            .map_err(|e| PkgError::io(format!("cannot create `{}`", tmp.display()), e))?;
        let mut co = git();
        co.env("GIT_INDEX_FILE", &index)
            .args([
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.symlinks=false",
                "-c",
                "core.hooksPath=",
            ])
            .arg("--git-dir")
            .arg(&db)
            .arg("--work-tree")
            .arg(&tmp)
            .args(["checkout", "--quiet", commit, "--", "."]);
        let result = run(co, url);
        let _ = fs::remove_file(&index);
        if let Err(e) = result {
            let _ = fs::remove_dir_all(&tmp);
            return Err(e);
        }
        if let Err(e) = sha256::package_files(&tmp) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(PkgError::msg(format!("package `{name}` was rejected: {e}")));
        }
        if fs::rename(&tmp, &dest).is_err() {
            let _ = fs::remove_dir_all(&tmp);
            if !dest.is_dir() {
                return Err(PkgError::msg(format!("cannot create `{}`", dest.display())));
            }
        }
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        for ok in [
            "https://github.com/x/y",
            "ssh://git@github.com/x/y.git",
            "git@github.com:x/y.git",
            "file:///srv/repo",
            "/srv/repo",
            "../repo",
            "C:\\repos\\x",
        ] {
            assert!(validate_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "ext::sh -c touch% /tmp/pwned",
            "fd::17",
            "http://example.com/x",
            "git://example.com/x",
            "ftp://example.com/x",
            "-uhelp",
            "https://x/y z",
            "",
            "foo:bar",
        ] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
        assert!(is_remote("git@github.com:x/y"));
        assert!(!is_remote("../x"));
    }

    #[test]
    fn refs() {
        assert!(validate_ref("v1.0.0").is_ok());
        assert!(validate_ref("feature/x").is_ok());
        assert!(validate_ref("0123abcd").is_ok());
        for bad in ["", "-x", "a..b", "a b", "x^", "/x", "a:b"] {
            assert!(validate_ref(bad).is_err(), "{bad}");
        }
    }
}
