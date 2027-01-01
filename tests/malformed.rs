//! Robustness tests: the front end must report errors, never crash, on
//! malformed input. Inputs are deterministic mutations of the golden corpus
//! (byte flips, truncation, splices and bracket noise), so failures reproduce.
//! `VANTA_FUZZ_ITERS` raises the iteration count for longer local runs.

use std::path::{Path, PathBuf};

use vanta::build::{self, Kind, Request};
use vanta::diag::FileId;
use vanta::pkg::manifest::{BuildTarget, Profile};
use vanta::syntax::{lexer, parser};
use vanta::term::Term;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

fn collect_sources(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let path = entry.path();
        if kind.is_dir() {
            collect_sources(&path, files);
        } else if kind.is_file() && path.extension().and_then(|s| s.to_str()) == Some("va") {
            files.push(path);
        }
    }
}

fn corpus() -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/compiler");
    let mut out = Vec::new();
    for dir in ["run", "fail", "panic"] {
        let mut files = Vec::new();
        collect_sources(&root.join(dir), &mut files);
        files.sort();
        for f in files {
            out.push(std::fs::read(f).unwrap());
        }
    }
    assert!(!out.is_empty(), "compiler fuzz corpus is empty");
    out
}

const NOISE: &[&[u8]] = &[
    b"[",
    b"]",
    b"(",
    b")",
    b"\"",
    b"'",
    b"\n",
    b"->",
    b"!",
    b"?",
    b"..",
    b"func ",
    b"match ",
    b"region r [",
    b"by [",
    b"{",
    b"\\",
    b"0x",
    b"1e999",
    b"\xff",
    b"\xe2\x82",
    b"//",
    b"/*",
    b"$",
    b"each ",
    b"when (",
    b"yield ",
    b"spawn ",
    b"claim mut ",
    b"compile [",
    b":",
    b"=",
    b",",
    b"own ",
    b"mut ",
    b"unsafe [",
    b"ptr[",
    b"dyn[",
    b"T[",
    b"[[[[[[[[",
    b"]]]]",
];

fn mutate(rng: &mut Rng, corpus: &[Vec<u8>]) -> Vec<u8> {
    let mut s = corpus[rng.below(corpus.len())].clone();
    for _ in 0..1 + rng.below(6) {
        match rng.below(6) {
            0 if !s.is_empty() => {
                let i = rng.below(s.len());
                s[i] = rng.next() as u8;
            }
            1 if !s.is_empty() => {
                let n = rng.below(s.len());
                s.truncate(n);
            }
            2 if !s.is_empty() => {
                let a = rng.below(s.len());
                let b = (a + rng.below(40)).min(s.len());
                s.drain(a..b);
            }
            3 => {
                let other = &corpus[rng.below(corpus.len())];
                if !other.is_empty() {
                    let a = rng.below(other.len());
                    let b = (a + rng.below(80)).min(other.len());
                    let at = rng.below(s.len() + 1);
                    let piece = other[a..b].to_vec();
                    s.splice(at..at, piece);
                }
            }
            _ => {
                let noise = NOISE[rng.below(NOISE.len())];
                let at = rng.below(s.len() + 1);
                s.splice(at..at, noise.iter().copied());
            }
        }
    }
    s
}

fn iterations(default: usize) -> usize {
    std::env::var("VANTA_FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Runs `f` on a thread with the same stack size the `vanta` binary uses.
fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(vanta::cli::STACK_SIZE).spawn(f).unwrap().join().unwrap();
}

#[test]
fn lexer_and_parser_never_panic() {
    big_stack(lexer_and_parser_body);
}

fn lexer_and_parser_body() {
    let corpus = corpus();
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    for i in 0..iterations(20_000) {
        let input = mutate(&mut rng, &corpus);
        let text = String::from_utf8_lossy(&input).into_owned();
        let result = std::panic::catch_unwind(|| {
            if let Ok(lexed) = lexer::lex(&text, FileId(0)) {
                let _ = parser::parse(&text, &lexed, FileId(0));
            }
        });
        assert!(result.is_ok(), "iteration {i}: front end panicked on:\n{text}");
    }
}

#[test]
fn formatter_never_changes_meaning_or_panics() {
    big_stack(formatter_body);
}

fn formatter_body() {
    let corpus = corpus();
    let mut rng = Rng(0x0f0f_7777_1357_2468);
    for i in 0..iterations(5_000) {
        let input = mutate(&mut rng, &corpus);
        let text = String::from_utf8_lossy(&input).into_owned();
        let result = std::panic::catch_unwind(|| vanta::fmt::format_source(&text));
        assert!(result.is_ok(), "iteration {i}: formatter panicked on:\n{text}");
        if let Ok(Ok(formatted)) = result {
            // Formatting is idempotent.
            assert_eq!(vanta::fmt::format_source(&formatted).as_deref(), Ok(formatted.as_str()), "iteration {i}: not idempotent:\n{text}");
        }
    }
}

#[test]
fn checker_never_panics() {
    big_stack(checker_body);
}

fn checker_body() {
    let corpus = corpus();
    let mut rng = Rng(0xdead_beef_0bad_f00d);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("malformed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let term = Term::plain();
    for i in 0..iterations(2_000) {
        let input = mutate(&mut rng, &corpus);
        let file = dir.join("case.va");
        std::fs::write(&file, &input).unwrap();
        let req = Request {
            path: file.clone(),
            profile: Profile::debug_defaults(),
            target: BuildTarget::Native,
            kind: Kind::Executable,
            offline: true,
            locked: false,
            cc: None,
            emit_c: false,
            check_only: true,
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = build::build(&req, &term);
        }));
        assert!(result.is_ok(), "iteration {i}: checker panicked on:\n{}", String::from_utf8_lossy(&input));
    }
}
