//! End-to-end tests of the package manager, driving the real `vanta` binary
//! in temporary directories with a private `VANTA_HOME` and toolchain root.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Sandbox {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir()
            .join("vanta-pkg-tests")
            .join(format!("{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        for sub in ["packages", "stdlib", "runtime"] {
            fs::create_dir_all(dir.join("root").join(sub)).unwrap();
        }
        Sandbox { dir }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    fn run(&self, cwd: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vanta"))
            .args(args)
            .current_dir(self.path(cwd))
            .env("VANTA_HOME", self.home())
            .env("VANTA_ROOT", self.path("root"))
            .env("NO_COLOR", "1")
            .env_remove("VANTA_OFFLINE")
            .env_remove("VANTA_CC")
            .env_remove("VANTA_JOBS")
            .output()
            .expect("run vanta")
    }

    /// Runs and asserts success; returns stderr (status output).
    fn ok(&self, cwd: &str, args: &[&str]) -> String {
        let out = self.run(cwd, args);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success(),
            "vanta {args:?} failed:\n{stderr}\n{}",
            String::from_utf8_lossy(&out.stdout)
        );
        stderr
    }

    /// Runs and asserts failure; returns stderr.
    fn fails(&self, cwd: &str, args: &[&str]) -> String {
        let out = self.run(cwd, args);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            !out.status.success(),
            "vanta {args:?} unexpectedly succeeded:\n{stderr}"
        );
        stderr
    }

    fn write(&self, rel: &str, contents: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
    }

    /// A library project at `rel` with the given extra manifest text.
    fn library(&self, rel: &str, name: &str, version: &str, extra: &str) {
        self.write(
            &format!("{rel}/vanta.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\n{extra}"),
        );
        self.write(
            &format!("{rel}/src/lib.va"),
            &format!("module {}\n", name.replace('-', "_")),
        );
    }

    /// A package version in the fake toolchain's source library (srclib).
    fn srclib(&self, dir: &str, name: &str, version: &str) {
        self.library(
            &format!("root/packages/{dir}"),
            name,
            version,
            "description = \"Test package\"\n",
        );
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn have_git() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=Vanta Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn new_creates_the_project_layout() {
    let s = Sandbox::new("new");
    s.ok("", &["new", "hello-world"]);
    for file in [
        "vanta.toml",
        "vanta.lock",
        "README.md",
        ".gitignore",
        "src/main.va",
        "tests/main_test.va",
        "examples/.gitkeep",
        "assets/.gitkeep",
    ] {
        assert!(s.path("hello-world").join(file).is_file(), "missing {file}");
    }
    assert_eq!(
        s.read("hello-world/src/main.va"),
        "module hello_world\n\nuse std.io\n\nfunc main() -> i32 [\n    io.print(\"Hello from hello-world!\")\n    return 0\n]\n"
    );
    assert_eq!(
        s.read("hello-world/tests/main_test.va"),
        "module hello_world_test\n\ntest \"arithmetic works\" [\n    assert 1 + 1 == 2\n]\n"
    );
    assert_eq!(
        s.read("hello-world/vanta.toml"),
        "[package]\nname = \"hello-world\"\nversion = \"0.1.0\"\ndescription = \"A Vanta application\"\n\n[build]\nentry = \"src/main.va\"\n\n[dependencies]\n"
    );
    assert_eq!(s.read("hello-world/.gitignore"), "/build/\n");
    assert!(
        s.read("hello-world/vanta.lock")
            .starts_with("# This file is generated by vanta.")
    );
    if have_git() {
        assert!(s.path("hello-world/.git").is_dir(), "new should git init");
    }

    s.ok("", &["new", "mathlib", "--lib"]);
    assert_eq!(
        s.read("mathlib/src/lib.va"),
        "module mathlib\n\n/// Adds two numbers.\npublic func add(a, b: i32) -> i32 = a + b\n"
    );
    assert!(
        s.read("mathlib/tests/main_test.va")
            .contains("use mathlib\n\ntest \"add\" [\n    assert mathlib.add(2, 3) == 5\n]")
    );
    assert!(!s.path("mathlib/src/main.va").exists());

    let err = s.fails("", &["new", "hello-world"]);
    assert!(err.contains("already exists"), "{err}");
    let err = s.fails("", &["new", "Bad Name"]);
    assert!(err.contains("invalid package name"), "{err}");
}

#[test]
fn init_uses_the_current_directory() {
    let s = Sandbox::new("init");
    s.write("my-app/src/main.va", "module custom\n");
    s.ok("my-app", &["init"]);
    assert!(s.read("my-app/vanta.toml").contains("name = \"my-app\""));
    assert_eq!(
        s.read("my-app/src/main.va"),
        "module custom\n",
        "existing files are kept"
    );
    let err = s.fails("my-app", &["init"]);
    assert!(err.contains("already exists"), "{err}");

    fs::create_dir_all(s.path("Weird.Dir")).unwrap();
    s.ok("Weird.Dir", &["init", "--name", "tool", "--lib"]);
    assert!(s.read("Weird.Dir/vanta.toml").contains("name = \"tool\""));
    assert!(s.path("Weird.Dir/src/lib.va").is_file());
}

#[test]
fn add_and_remove_path_dependencies() {
    let s = Sandbox::new("path");
    s.ok("", &["new", "app"]);
    s.library("geometry", "geometry", "0.3.0", "");
    let manifest_before = s.read("app/vanta.toml");
    s.ok("app", &["add", "--path", "../geometry"]);
    let manifest = s.read("app/vanta.toml");
    assert!(
        manifest.contains("[dependencies]\ngeometry = { path = \"../geometry\" }\n"),
        "{manifest}"
    );
    let lock = s.read("app/vanta.lock");
    assert!(
        lock.contains("name = \"geometry\"\nversion = \"0.3.0\"\nsource = \"path+../geometry\"\n"),
        "{lock}"
    );
    assert!(
        !lock.contains("checksum"),
        "path packages are not checksummed: {lock}"
    );

    let err = s.fails("app", &["add", "--dev", "--path", "../geometry"]);
    assert!(err.contains("listed in both"), "{err}");
    // Adding to a second table is rejected by manifest validation and nothing changes.
    let s2 = s.read("app/vanta.toml");
    assert_eq!(s2, manifest);

    s.ok("app", &["remove", "geometry"]);
    assert_eq!(s.read("app/vanta.toml"), manifest_before);
    assert!(!s.read("app/vanta.lock").contains("geometry"));

    let err = s.fails("app", &["remove", "geometry"]);
    assert!(err.contains("`geometry` is not in [dependencies]"), "{err}");
    let err = s.fails("app", &["add", "--path", "../missing"]);
    assert!(err.contains("does not exist"), "{err}");
}

#[test]
fn transitive_path_dependencies_are_ordered() {
    let s = Sandbox::new("transitive");
    s.library("c", "c", "1.0.0", "");
    s.library(
        "b",
        "b",
        "0.2.0",
        "[dependencies]\nc = { path = \"../c\", version = \"1\" }\n",
    );
    s.library(
        "app",
        "app",
        "0.1.0",
        "[dependencies]\nb = { path = \"../b\" }\n",
    );
    let err = s.ok("app", &["install"]);
    assert!(err.contains("2 packages installed"), "{err}");
    let lock = s.read("app/vanta.lock");
    assert!(
        lock.contains(
            "name = \"b\"\nversion = \"0.2.0\"\nsource = \"path+../b\"\ndependencies = [\"c\"]"
        ),
        "{lock}"
    );
    assert!(lock.contains("source = \"path+../c\""), "{lock}");
    let out = s.run("app", &["list", "--plain"]);
    let tree = String::from_utf8_lossy(&out.stdout);
    assert!(
        tree.contains("`-- b v0.2.0 (../b)\n    `-- c v1.0.0 (../c)"),
        "{tree}"
    );

    // A version requirement that the path package does not meet.
    s.library(
        "b",
        "b",
        "0.2.0",
        "[dependencies]\nc = { path = \"../c\", version = \"2\" }\n",
    );
    let err = s.fails("app", &["install"]);
    assert!(err.contains("requires `c ^2`, but"), "{err}");

    // A cycle.
    s.library(
        "c",
        "c",
        "1.0.0",
        "[dependencies]\nb = { path = \"../b\" }\n",
    );
    s.library(
        "b",
        "b",
        "0.2.0",
        "[dependencies]\nc = { path = \"../c\" }\n",
    );
    let err = s.fails("app", &["install"]);
    assert!(
        err.contains("dependency cycle: app -> b -> c -> b") || err.contains("dependency cycle"),
        "{err}"
    );
}

#[test]
fn srclib_registry_add_picks_the_newest_version() {
    let s = Sandbox::new("srclib");
    s.srclib("vector-0.1.0", "vector", "0.1.0");
    s.srclib("vector-0.2.0", "vector", "0.2.0");
    s.ok("", &["new", "app"]);
    let err = s.ok("app", &["add", "vector"]);
    assert!(
        err.contains("Adding  vector v0.2.0 (srclib) to [dependencies]"),
        "{err}"
    );
    assert!(err.contains("Installing  vector v0.2.0 (srclib)"), "{err}");
    assert!(
        s.read("app/vanta.toml")
            .contains("vector = { version = \"0.2.0\" }")
    );
    let lock = s.read("app/vanta.lock");
    assert!(
        lock.contains("source = \"registry+srclib\"\nchecksum = \"sha256:"),
        "{lock}"
    );

    s.ok("app", &["add", "vector@0.1"]);
    assert!(
        s.read("app/vanta.toml")
            .contains("vector = { version = \"0.1\" }")
    );
    assert!(s.read("app/vanta.lock").contains("version = \"0.1.0\""));

    let err = s.fails("app", &["add", "nothing"]);
    assert!(
        err.contains("package `nothing` was not found in registry `srclib`"),
        "{err}"
    );

    let out = s.run("app", &["search", "vec"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("vector") && stdout.contains("v0.2.0") && stdout.contains("Test package"),
        "{stdout}"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("no public online registry"));
}

#[test]
fn lockfile_is_stable_and_locked_mode_fails_on_changes() {
    let s = Sandbox::new("stable");
    s.srclib("vector", "vector", "0.1.0");
    s.library(
        "app",
        "app",
        "0.1.0",
        "[dependencies]\nvector = \"0.1.0\"\n",
    );
    let first = s.ok("app", &["install"]);
    assert!(first.contains("Locking"), "{first}");
    let lock = s.read("app/vanta.lock");
    let modified = fs::metadata(s.path("app/vanta.lock"))
        .unwrap()
        .modified()
        .unwrap();
    let second = s.ok("app", &["install"]);
    assert!(
        !second.contains("Locking"),
        "second install must not rewrite the lock: {second}"
    );
    assert_eq!(s.read("app/vanta.lock"), lock);
    assert_eq!(
        fs::metadata(s.path("app/vanta.lock"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    s.ok("app", &["install", "--locked"]);

    let out = s.run("app", &["--json", "install"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout
            .lines()
            .all(|l| l.starts_with('{') && l.ends_with('}')),
        "{stdout}"
    );
    assert!(stdout.contains("\"lock_changed\":false"), "{stdout}");
    assert!(out.stderr.is_empty(), "json mode keeps stderr quiet");

    s.library("other", "other", "0.1.0", "");
    s.library(
        "app",
        "app",
        "0.1.0",
        "[dependencies]\nvector = \"0.1.0\"\nother = { path = \"../other\" }\n",
    );
    let err = s.fails("app", &["install", "--locked"]);
    assert!(
        err.contains("vanta.lock needs to be updated") && err.contains("--locked"),
        "{err}"
    );
    assert_eq!(s.read("app/vanta.lock"), lock, "--locked never writes");
}

#[test]
fn checksum_tampering_is_detected() {
    let s = Sandbox::new("tamper");
    s.srclib("vector", "vector", "0.1.0");
    s.library(
        "app",
        "app",
        "0.1.0",
        "[dependencies]\nvector = \"0.1.0\"\n",
    );
    s.ok("app", &["install"]);
    s.write(
        "root/packages/vector/src/lib.va",
        "module vector\n// injected\n",
    );
    let err = s.fails("app", &["install"]);
    assert!(
        err.contains("checksum mismatch for `vector v0.1.0`"),
        "{err}"
    );
    assert!(
        err.contains("vanta.lock expects sha256:") && err.contains("files hash to"),
        "{err}"
    );
    // Updating the package explicitly accepts the new contents.
    let out = s.ok("app", &["update", "vector"]);
    assert!(out.contains("changed since it was locked"), "{out}");
    s.ok("app", &["install"]);
}

#[test]
fn conflicting_requirements_are_reported_with_both_chains() {
    let s = Sandbox::new("conflict");
    s.srclib("vector-0.1.0", "vector", "0.1.0");
    s.srclib("vector-0.2.0", "vector", "0.2.0");
    s.library(
        "alpha",
        "alpha",
        "1.0.0",
        "[dependencies]\nvector = \"0.1\"\n",
    );
    s.library(
        "beta",
        "beta",
        "1.0.0",
        "[dependencies]\nvector = \"0.2\"\n",
    );
    s.library(
        "app",
        "app",
        "0.1.0",
        "[dependencies]\nalpha = { path = \"../alpha\" }\nbeta = { path = \"../beta\" }\n",
    );
    let err = s.fails("app", &["install"]);
    assert!(
        err.contains("conflicting requirements for package `vector`"),
        "{err}"
    );
    assert!(err.contains("app -> alpha requires `vector ^0.1`"), "{err}");
    assert!(err.contains("app -> beta requires `vector ^0.2`"), "{err}");
    assert!(err.contains("available in srclib: 0.1.0, 0.2.0"), "{err}");

    // When one version satisfies everything, it is found even if the first
    // requirement alone would have chosen a newer one.
    s.library(
        "alpha",
        "alpha",
        "1.0.0",
        "[dependencies]\nvector = \">=0.1\"\n",
    );
    s.library(
        "beta",
        "beta",
        "1.0.0",
        "[dependencies]\nvector = \"0.1\"\n",
    );
    s.ok("app", &["install"]);
    let lock = s.read("app/vanta.lock");
    assert!(
        lock.contains("name = \"vector\"\nversion = \"0.1.0\""),
        "{lock}"
    );
}

#[test]
fn vendored_packages_are_used_offline() {
    let s = Sandbox::new("vendor");
    s.srclib("vector", "vector", "0.1.0");
    s.library(
        "app",
        "app",
        "0.1.0",
        "[dependencies]\nvector = \"0.1.0\"\n",
    );
    s.ok("app", &["vendor"]);
    assert!(s.path("app/vendor/vector-0.1.0/vanta.toml").is_file());
    fs::remove_dir_all(s.path("root/packages/vector")).unwrap();
    s.ok("app", &["install", "--offline", "--locked"]);
    // Tampering with the vendored copy is caught as well.
    s.write(
        "app/vendor/vector-0.1.0/src/lib.va",
        "module vector\n// changed\n",
    );
    let err = s.fails("app", &["install", "--offline"]);
    assert!(
        err.contains("checksum mismatch for `vector v0.1.0`"),
        "{err}"
    );
}

#[test]
fn configured_directory_registry() {
    let s = Sandbox::new("registry");
    s.library("registry/packages/matrix-0.4.0", "matrix", "0.4.0", "");
    let sum =
        vanta::pkg::sha256::package_checksum(&s.path("registry/packages/matrix-0.4.0")).unwrap();
    s.write("registry/registry.toml", "name = \"corp\"\nprotocol = 1\n");
    s.write(
        "registry/index/matrix.toml",
        &format!("description = \"Matrices\"\n[[version]]\nversion = \"0.4.0\"\nchecksum = \"{sum}\"\npath = \"packages/matrix-0.4.0\"\n"),
    );
    s.write(
        "home/config.toml",
        "[registries.corp]\nindex = \"../registry\"\n",
    );
    s.ok("", &["new", "app"]);
    s.ok("app", &["add", "matrix", "--registry", "corp"]);
    assert!(
        s.read("app/vanta.toml")
            .contains("matrix = { version = \"0.4.0\", registry = \"corp\" }")
    );
    assert!(
        s.read("app/vanta.lock")
            .contains("source = \"registry+corp\"")
    );

    // The registry now claims a different checksum for the same version.
    s.write(
        "registry/index/matrix.toml",
        &format!("[[version]]\nversion = \"0.4.0\"\nchecksum = \"sha256:{}\"\npath = \"packages/matrix-0.4.0\"\n", "0".repeat(64)),
    );
    let err = s.fails("app", &["install"]);
    assert!(
        err.contains("checksum mismatch for `matrix v0.4.0`") && err.contains("registry publishes"),
        "{err}"
    );

    let err = s.fails("app", &["add", "x", "--registry", "nope"]);
    assert!(err.contains("unknown registry `nope`"), "{err}");
}

#[test]
fn git_dependencies_with_tags_and_offline_cache() {
    if !have_git() {
        eprintln!("skipping: git is not installed");
        return;
    }
    let s = Sandbox::new("git");
    let repo = s.path("netlib");
    s.library("netlib", "netlib", "1.0.0", "");
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "v1"]);
    git(&repo, &["tag", "v1.0.0"]);
    let v1 = git(&repo, &["rev-parse", "HEAD"]);
    s.library("netlib", "netlib", "2.0.0", "");
    git(&repo, &["commit", "--quiet", "-am", "v2"]);
    git(&repo, &["tag", "v2.0.0"]);

    let url = format!("file://{}", repo.display()).replace('\\', "/");
    s.ok("", &["new", "app"]);
    let out = s.ok("app", &["add", "netlib", "--git", &url, "--tag", "v1.0.0"]);
    assert!(out.contains("Downloading"), "{out}");
    let lock = s.read("app/vanta.lock");
    assert!(
        lock.contains(&format!("source = \"git+{url}?tag=v1.0.0#{v1}\"")),
        "{lock}"
    );
    assert!(lock.contains("version = \"1.0.0\""), "{lock}");
    let checkout = s
        .home()
        .join("cache/git/checkouts")
        .join(format!("netlib-{}", &v1[..12]));
    assert!(checkout.join("vanta.toml").is_file());

    // Offline from the cache, even with the repository gone.
    fs::rename(&repo, s.path("netlib-moved")).unwrap();
    let out = s.ok("app", &["install", "--offline"]);
    assert!(
        !out.contains("Downloading") && !out.contains("Fetching"),
        "{out}"
    );
    let err = s.fails(
        "app",
        &[
            "add",
            "other",
            "--git",
            "file:///nonexistent/repo.git",
            "--offline",
        ],
    );
    assert!(err.contains("not in the git cache"), "{err}");
    fs::rename(s.path("netlib-moved"), &repo).unwrap();

    // Switching the tag updates the lock.
    let manifest = s.read("app/vanta.toml").replace("v1.0.0", "v2.0.0");
    s.write("app/vanta.toml", &manifest);
    let out = s.ok("app", &["install"]);
    assert!(out.contains("netlib v1.0.0 -> v2.0.0"), "{out}");
    let err = s.fails("app", &["add", "evil", "--git", "ext::sh -c id"]);
    assert!(err.contains("transport helpers"), "{err}");
}

#[cfg(unix)]
#[test]
fn git_packages_with_symlinks_are_rejected() {
    if !have_git() {
        eprintln!("skipping: git is not installed");
        return;
    }
    let s = Sandbox::new("symlink");
    let repo = s.path("evil");
    s.library("evil", "evil", "0.1.0", "");
    std::os::unix::fs::symlink("/etc/passwd", repo.join("src/secret.va")).unwrap();
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "evil"]);
    let url = format!("file://{}", repo.display());
    s.library(
        "app",
        "app",
        "0.1.0",
        &format!("[dependencies]\nevil = {{ git = \"{url}\" }}\n"),
    );
    let err = s.fails("app", &["install"]);
    assert!(err.contains("symbolic link"), "{err}");
}

#[test]
fn manifest_errors_point_at_the_problem() {
    let s = Sandbox::new("diagnostics");
    s.write(
        "app/vanta.toml",
        "[package]\nname = \"app\"\nverison = \"0.1.0\"\n",
    );
    let out = s.run("app", &["install"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("error: unknown key `verison` in [package]"),
        "{err}"
    );
    assert!(err.contains("vanta.toml:3:1"), "{err}");
    assert!(err.contains("= help: did you mean `version`?"), "{err}");
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn command_line_errors_are_strict() {
    let s = Sandbox::new("cli");
    s.ok("", &["new", "app"]);
    let out = s.run("app", &["install", "--ofline"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("did you mean `--offline`?"));
    let out = s.run("app", &["add", "--help"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage: vanta add"));
    let err = s.fails("app", &["add", "--tag", "v1", "x"]);
    assert!(err.contains("needs `--git <url>`"), "{err}");
}

#[test]
fn clean_removes_build_output_and_cache() {
    let s = Sandbox::new("clean");
    s.ok("", &["new", "app"]);
    s.write("app/build/out.bin", "12345");
    s.write("home/cache/git/db/x/file", "abc");
    s.ok("app", &["clean"]);
    assert!(!s.path("app/build").exists());
    assert!(s.home().join("cache").exists());
    let out = s.ok("app", &["clean", "--cache"]);
    assert!(out.contains("Removing") && out.contains("cache"), "{out}");
    assert!(!s.home().join("cache").exists());
}
