//! Locations of the toolchain's bundled files and the user's Vanta home.
//!
//! Layout of an installed toolchain (portable archive or install script):
//!
//! ```text
//! <root>/bin/vanta[.exe]
//! <root>/stdlib/       the standard library (`use std.*`)
//! <root>/runtime/      C runtime used by the C backend
//! <root>/packages/     the source library, a built-in local registry named `srclib`
//! <root>/templates/    project templates (optional)
//! ```
//!
//! In a source checkout the root is the repository itself.

use std::env;
use std::path::{Path, PathBuf};

/// The toolchain root: `$VANTA_ROOT`, else the directory above the executable's
/// `bin/` when it contains `stdlib/`, else the source checkout this binary was built from.
pub fn toolchain_root() -> PathBuf {
    if let Some(root) = env::var_os("VANTA_ROOT").filter(|r| !r.is_empty()) {
        return PathBuf::from(root);
    }
    if let Ok(exe) = env::current_exe() {
        let exe = exe.canonicalize().unwrap_or(exe);
        for ancestor in exe.ancestors().skip(1).take(4) {
            if is_root(ancestor) {
                return ancestor.to_path_buf();
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn is_root(dir: &Path) -> bool {
    dir.join("stdlib").is_dir() && dir.join("runtime").is_dir()
}

pub fn stdlib_dir() -> PathBuf {
    toolchain_root().join("stdlib")
}

pub fn runtime_dir() -> PathBuf {
    toolchain_root().join("runtime")
}

/// The bundled source library (built-in registry `srclib`).
pub fn srclib_dir() -> PathBuf {
    toolchain_root().join("packages")
}

/// The user's Vanta home: `$VANTA_HOME`, else `~/.vanta` (`%USERPROFILE%\.vanta`).
/// Holds `config.toml`, the package cache and the build cache.
pub fn vanta_home() -> PathBuf {
    if let Some(home) = env::var_os("VANTA_HOME").filter(|h| !h.is_empty()) {
        return PathBuf::from(home);
    }
    let home = if cfg!(windows) {
        env::var_os("USERPROFILE")
    } else {
        env::var_os("HOME")
    };
    match home {
        Some(home) => PathBuf::from(home).join(".vanta"),
        None => env::temp_dir().join("vanta-home"),
    }
}

/// The host operating system name used by `[target.<os>]` tables and `target.os`.
pub fn host_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn host_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    }
}
