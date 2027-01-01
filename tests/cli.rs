//! Tests of the `vanta` command line: output modes, exit codes and the
//! project workflow (new, build, run, test, fmt, doc).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn vanta(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vanta"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("VANTA_HOME", dir.join(".vanta-home"))
        .env_remove("CI")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr)
}

fn temp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn version_and_help() {
    let d = temp("version");
    let o = vanta(&d, &["version"]);
    assert!(o.status.success());
    assert!(text(&o).starts_with(&format!("vanta {}", env!("CARGO_PKG_VERSION"))));
    let o = vanta(&d, &["--version"]);
    assert!(o.status.success());
    let o = vanta(&d, &["help"]);
    assert!(o.status.success());
    let t = text(&o);
    for cmd in ["build", "run", "check", "test", "fmt", "doc", "new", "add", "lsp"] {
        assert!(t.contains(cmd), "help lacks {cmd}");
    }
    let o = vanta(&d, &["help", "build"]);
    assert!(text(&o).contains("--release"));
}

#[test]
fn unknown_command_suggests() {
    let d = temp("unknown");
    let o = vanta(&d, &["buidl"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("vanta build"), "{}", text(&o));
}

#[test]
fn no_color_and_plain_output() {
    let d = temp("plain");
    std::fs::write(d.join("hello.va"), "use std.io\n\nfunc main() -> i32 [\n    io.print(\"hi\")\n    return 0\n]\n").unwrap();
    let o = vanta(&d, &["run", "hello.va"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains('\u{1b}'), "escape codes with NO_COLOR");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hi\n");
    let o = vanta(&d, &["run", "--quiet", "hello.va"]);
    assert_eq!(String::from_utf8_lossy(&o.stderr), "");
}

#[test]
fn json_diagnostics() {
    let d = temp("json");
    std::fs::write(d.join("bad.va"), "func main() -> i32 [\n    x: i32 = true\n    return x\n]\n").unwrap();
    let o = vanta(&d, &["check", "--json", "bad.va"]);
    assert_eq!(o.status.code(), Some(1));
    let out = String::from_utf8_lossy(&o.stdout);
    let line = out.lines().find(|l| l.contains("\"code\":\"V0204\"")).expect("a V0204 diagnostic line");
    assert!(line.starts_with('{') && line.ends_with('}'));
    assert!(line.contains("\"line\":2"), "{line}");
}

#[test]
fn diagnostics_are_rendered_like_rustc() {
    let d = temp("render");
    std::fs::write(d.join("bad.va"), "func main() -> i32 [\n    x: i32 = true\n    return x\n]\n").unwrap();
    let o = vanta(&d, &["check", "bad.va"]);
    let t = text(&o);
    assert!(t.contains("error[V0204]: incompatible types"), "{t}");
    assert!(t.contains("--> bad.va:2:"), "{t}");
    assert!(t.contains("2 |     x: i32 = true"), "{t}");
    assert!(t.contains('^'), "{t}");
}

#[test]
fn project_workflow() {
    let d = temp("workflow");
    let o = vanta(&d, &["new", "demo"]);
    assert!(o.status.success(), "{}", text(&o));
    let p = d.join("demo");
    for f in ["vanta.toml", "vanta.lock", "README.md", ".gitignore", "src/main.va", "tests/main_test.va"] {
        assert!(p.join(f).is_file(), "missing {f}");
    }
    let o = vanta(&p, &["run"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "Hello from demo!\n");
    let o = vanta(&p, &["build", "--release"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("release ["), "{}", text(&o));
    let exe = if cfg!(windows) { "demo.exe" } else { "demo" };
    let target = if cfg!(windows) { "x86_64-windows" } else { "x86_64-linux" };
    assert!(p.join("build").join(target).join("release").join(exe).is_file());
    // A second build is a cache hit.
    let o = vanta(&p, &["build", "--release"]);
    assert!(text(&o).contains("up to date"), "{}", text(&o));
    let o = vanta(&p, &["test"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("PASS"), "{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed"), "{}", text(&o));
    let o = vanta(&p, &["fmt", "--check"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = vanta(&p, &["doc"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(p.join("build/doc/index.html").is_file());
    let o = vanta(&p, &["check"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn failing_test_is_reported() {
    let d = temp("failing");
    assert!(vanta(&d, &["new", "t"]).status.success());
    let p = d.join("t");
    std::fs::write(
        p.join("tests/main_test.va"),
        "module t_test\n\ntest \"good\" [\n    assert 1 == 1\n]\n\ntest \"bad\" [\n    assert 1 == 2, \"one is not two\"\n]\n",
    )
    .unwrap();
    let o = vanta(&p, &["test"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let t = text(&o);
    assert!(t.contains("PASS") && t.contains("FAIL"), "{t}");
    assert!(t.contains("one is not two"), "{t}");
    assert!(t.contains("1 passed, 1 failed"), "{t}");
    let o = vanta(&p, &["test", "good"]);
    assert!(o.status.success(), "{}", text(&o));
}

#[test]
fn library_builds() {
    let d = temp("lib");
    let o = vanta(&d, &["new", "--lib", "mathlib"]);
    assert!(o.status.success(), "{}", text(&o));
    let p = d.join("mathlib");
    let o = vanta(&p, &["build"]);
    assert!(o.status.success(), "{}", text(&o));
    let target = if cfg!(windows) { "x86_64-windows" } else { "x86_64-linux" };
    let out = p.join("build").join(target).join("debug");
    // MinGW-w64 and Unix toolchains name it libmathlib.a; MSVC-style clang names it mathlib.lib.
    assert!(out.join("libmathlib.a").is_file() || out.join("mathlib.lib").is_file(), "no static library in {}", out.display());
    assert!(out.join("mathlib.h").is_file());
    let o = vanta(&p, &["build", "--shared"]);
    assert!(o.status.success(), "{}", text(&o));
    let dynl = if cfg!(windows) { "mathlib.dll" } else { "libmathlib.so" };
    assert!(out.join(dynl).is_file());
}

#[test]
fn fmt_rewrites_and_checks() {
    let d = temp("fmt");
    std::fs::write(d.join("a.va"), "func main()->i32 [\n  x=1+2\n      return x\n]\n").unwrap();
    let o = vanta(&d, &["fmt", "--check", "a.va"]);
    assert_eq!(o.status.code(), Some(1));
    let o = vanta(&d, &["fmt", "a.va"]);
    assert!(o.status.success());
    assert_eq!(std::fs::read_to_string(d.join("a.va")).unwrap(), "func main() -> i32 [\n    x = 1 + 2\n    return x\n]\n");
}

#[test]
fn bad_flags_are_rejected() {
    let d = temp("flags");
    let o = vanta(&d, &["build", "--target", "mars-64"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("unknown target"));
    let o = vanta(&d, &["build", "--frobnicate"]);
    assert_eq!(o.status.code(), Some(2));
    let o = vanta(&d, &["build"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("vanta.toml"));
}

#[test]
fn implicit_entry_return() {
    let d = temp("implicit_entry");
    std::fs::write(d.join("main.va"), "using std.io\nfunc main() -> i32 [\n    io.println(\"hello\")\n]\n").unwrap();
    let o = vanta(&d, &["run", "main.va"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hello\n");
    std::fs::write(d.join("main.va"), "func other() -> i32 [\n]\nfunc main() -> i32 [\n    return other()\n]\n").unwrap();
    let o = vanta(&d, &["check", "main.va"]);
    assert!(!o.status.success());
    assert!(text(&o).contains("V0211"), "{}", text(&o));
}
