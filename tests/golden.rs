//! Golden tests for the compiler.
//!
//! - `tests/compiler/run/*.va` must build and run; every `//> text` line is an
//!   expected line of standard output, and `//? exit N` sets the expected status.
//! - `tests/compiler/fail/*.va` must be rejected; the set of error codes must be
//!   exactly the `//! Vnnnn` lines.
//! - `tests/compiler/panic/*.va` must build, then stop with status 101 and a
//!   panic message containing the `//! panic: text` line.
//!
//! These tests need a C compiler (gcc or clang; MinGW-w64 or clang on Windows).

use std::path::{Path, PathBuf};
use std::process::Command;

fn vanta() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_vanta"));
    c.env("NO_COLOR", "1").env_remove("CI");
    c
}

fn cases(dir: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compiler").join(dir);
    let mut v: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "va")).collect();
    v.sort();
    assert!(!v.is_empty(), "no cases in {}", root.display());
    v
}

fn directives(path: &Path, prefix: &str) -> Vec<String> {
    let bytes = std::fs::read(path).unwrap();
    String::from_utf8_lossy(&bytes).lines().filter_map(|l| l.strip_prefix(prefix)).map(|s| s.trim_end().to_string()).collect()
}

/// Each case builds into its own scratch directory so tests can run in parallel.
fn scratch(path: &Path, kind: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("golden").join(kind).join(path.file_stem().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join(path.file_name().unwrap());
    std::fs::copy(path, &dest).unwrap();
    dest
}

#[test]
fn run_cases() {
    let mut failures = Vec::new();
    for case in cases("run") {
        let file = scratch(&case, "run");
        let out = vanta().args(["run", "-q"]).arg(&file).output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let expected: Vec<String> = directives(&case, "//> ");
        let want_exit: i32 = directives(&case, "//? exit ").first().map_or(0, |s| s.parse().unwrap());
        let got: Vec<&str> = stdout.lines().collect();
        if got != expected || out.status.code() != Some(want_exit) {
            failures.push(format!(
                "{}: exit {:?} (want {want_exit})\n--- expected\n{}\n--- got\n{}\n--- stderr\n{}",
                case.display(),
                out.status.code(),
                expected.join("\n"),
                stdout,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn fail_cases() {
    let mut failures = Vec::new();
    for case in cases("fail") {
        let out = vanta().args(["check", "--json"]).arg(&case).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        let mut got: Vec<String> = text
            .lines()
            .filter(|l| l.contains("\"severity\":\"error\""))
            .filter_map(|l| l.split("\"code\":\"").nth(1).map(|r| r[..5].to_string()))
            .collect();
        got.sort();
        got.dedup();
        let mut want: Vec<String> = directives(&case, "//! ");
        want.sort();
        want.dedup();
        if got != want || out.status.success() {
            failures.push(format!("{}: want {want:?}, got {got:?} (exit {:?})\n{text}", case.display(), out.status.code()));
        }
        // The human-readable rendering must not crash and must name the code.
        let human = vanta().arg("check").arg(&case).output().unwrap();
        let human_text = String::from_utf8_lossy(&human.stderr);
        for w in &want {
            if !human_text.contains(&format!("error[{w}]")) {
                failures.push(format!("{}: rendered output lacks error[{w}]:\n{human_text}", case.display()));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn panic_cases() {
    let mut failures = Vec::new();
    for case in cases("panic") {
        let file = scratch(&case, "panic");
        let out = vanta().args(["run", "-q"]).arg(&file).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let want = directives(&case, "//! panic: ");
        let ok = out.status.code() == Some(101) && want.iter().all(|w| stderr.contains(&format!("panic: {w}")) || stderr.contains(w.as_str()));
        if !ok {
            failures.push(format!("{}: exit {:?}, want 101 with {want:?}\n{stderr}", case.display(), out.status.code()));
        }
        // The panic names the source line.
        if !stderr.contains(&format!("{}:", file.file_name().unwrap().to_string_lossy())) {
            failures.push(format!("{}: panic location missing:\n{stderr}", case.display()));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
