//! Every example in `examples/` must build and print `expected_output.txt`.
//! Optional files: `args.txt` (program arguments, one per line) and
//! `stdin.txt` (standard input). The freestanding example is linked into its
//! C host program, which is then run.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == "build" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(&name));
        } else {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

fn run_example(src: &Path) -> Result<(), String> {
    let name = src.file_name().unwrap().to_string_lossy().to_string();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("examples").join(&name);
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(src, &dir);
    let expected = std::fs::read_to_string(dir.join("expected_output.txt")).map_err(|e| format!("{name}: {e}"))?.replace("\r\n", "\n");
    let vanta = env!("CARGO_BIN_EXE_vanta");
    let output = if dir.join("host/host.c").is_file() {
        let b = Command::new(vanta).args(["build", "-q"]).current_dir(&dir).output().unwrap();
        if !b.status.success() {
            return Err(format!("{name}: build failed\n{}", String::from_utf8_lossy(&b.stderr)));
        }
        let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
        let obj = dir.join(format!("build/{arch}-freestanding/debug/{name}.o"));
        let host = dir.join(if cfg!(windows) { "host-bin.exe" } else { "host-bin" });
        let cc = std::env::var("CC").unwrap_or_else(|_| if cfg!(windows) { "gcc".into() } else { "cc".into() });
        let l = Command::new(&cc).arg(dir.join("host/host.c")).arg(&obj).arg("-o").arg(&host).output().map_err(|e| format!("{name}: cannot run {cc}: {e}"))?;
        if !l.status.success() {
            return Err(format!("{name}: linking the host failed\n{}", String::from_utf8_lossy(&l.stderr)));
        }
        Command::new(&host).output().unwrap()
    } else {
        let args: Vec<String> = std::fs::read_to_string(dir.join("args.txt")).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
        let stdin = std::fs::read(dir.join("stdin.txt")).ok();
        let mut child = Command::new(vanta)
            .args(["run", "-q", "--"])
            .args(&args)
            .current_dir(&dir)
            .env("NO_COLOR", "1")
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = stdin {
            child.stdin.take().unwrap().write_all(&input).unwrap();
        }
        child.wait_with_output().unwrap()
    };
    let got = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    if !output.status.success() || got != expected {
        return Err(format!(
            "{name}: exit {:?}\n--- expected\n{expected}--- got\n{got}--- stderr\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

#[test]
fn examples_produce_expected_output() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut dirs: Vec<PathBuf> =
        std::fs::read_dir(&root).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.join("vanta.toml").is_file()).collect();
    dirs.sort();
    assert!(dirs.len() >= 10, "expected at least 10 examples, found {}", dirs.len());
    let failures: Vec<String> = dirs.iter().filter_map(|d| run_example(d).err()).collect();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
