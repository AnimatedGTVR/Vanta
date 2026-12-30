# Contributing to Vanta

Bug reports, test cases and fixes are welcome. Please open an issue before
starting on a large change, so we can agree on the design first.

## Building

You need Rust 1.85 or newer and GCC or Clang.

```sh
cargo build                          # debug build: target/debug/vanta
cargo test                           # unit, golden, CLI, fuzz, package and example tests
./target/debug/vanta test tests/stdlib
for p in packages/*/; do ./target/debug/vanta test "$p"; done
scripts/sanitize.sh                  # generated code under ASan and UBSan (Linux)
```

A `vanta` binary built in this repository uses the repository's `stdlib/`
and `runtime/` directly, so changes to them take effect without
reinstalling.

On machines with little memory, limit parallel jobs with
`CARGO_BUILD_JOBS=4`.

## Before sending a change

CI runs these and fails on any difference:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
./target/debug/vanta fmt --check stdlib examples packages tests/compiler/run tests/stdlib
cargo test --locked
```

CI also runs the tests and every example on Windows, so avoid
Linux-only assumptions in tests (paths, shell commands) or guard them with
`compile when (target.os == "linux") [ ... ]`.

## Repository layout

| path | contents |
|---|---|
| `src/syntax/` | lexer, parser, AST |
| `src/sema/` | module loading, name collection, type checking (`check/`), constant evaluation, ownership checking (`own.rs`) |
| `src/codegen/` | C code generation |
| `src/build.rs` | build driver: C compiler detection, flags, caching, linking |
| `src/pkg/` | package manager: manifests, semver, resolution, lockfile, git, registries |
| `src/cli.rs`, `src/term.rs` | commands and terminal output |
| `src/fmt.rs`, `src/doc.rs`, `src/lsp.rs`, `src/tui.rs` | tools |
| `runtime/` | the C runtime linked into every hosted program |
| `stdlib/` | the standard library, in Vanta |
| `packages/` | the bundled source library (srclib) |
| `tests/compiler/` | golden tests: `run/`, `fail/`, `panic/` |
| `tests/stdlib/` | standard library tests |
| `examples/`, `benchmarks/`, `safety/` | examples, benchmarks, safety comparison |
| `editors/` | VS Code and Vim syntax support |
| `docs/` | documentation |

[docs/architecture.md](docs/architecture.md) explains how the phases fit
together.

## Tests

Most language changes need a golden test:

- `tests/compiler/run/<name>.va`: the program must compile and print the
  lines given as `//> text` comments. `//? exit N` sets the expected exit
  status.
- `tests/compiler/fail/<name>.va`: the program must fail to compile with
  exactly the diagnostic codes given as `//! V0204` comments.
- `tests/compiler/panic/<name>.va`: the program must panic with the message
  in `//! panic: text`.

A new diagnostic needs a `fail/` test and an entry in
[docs/diagnostics.md](docs/diagnostics.md). Diagnostic codes are grouped
by range: V00 warnings, V01 syntax, V02 types, V03 ownership, V04
compile-time evaluation, V05 names and items, V06 regions and tactics, V07
concurrency, V08 unsafe and interop, V09 backend.

A standard library change needs tests in `tests/stdlib/tests/` and, if it
changes a module's status, an update to `stdlib/STATUS.md`.

## Writing documentation

Describe what the code does today. Features that are planned go in
[docs/roadmap.md](docs/roadmap.md), and known gaps in
[docs/limitations.md](docs/limitations.md). Examples in the documentation
must compile: `python3 scripts/check_docs.py docs/*.md docs/release-notes/v0.2.0.md README.md` checks
every `vanta` block (CI runs it). Mark a block `<!-- run -->` to compare its
output with the `text` block after it, `<!-- fails -->` for an intentional
error, and `<!-- skip -->` for grammar sketches.

The documentation is also the website (<https://animatedgtvr.github.io/Vanta/>),
published by the `Website` workflow on every push to `main`. It is built with
[mdBook](https://rust-lang.github.io/mdBook/): `book.toml` is in the
repository root, the table of contents is `docs/SUMMARY.md`, and
`mdbook serve --open` previews it (the output goes to `target/book`). A new
page must be added to `docs/SUMMARY.md` to appear in the book. Link to files
outside `docs/` with a full GitHub URL so the link works in the book too.

Benchmark and safety results must come from running `benchmarks/run.py` and
`safety/run.py`. Do not edit result tables by hand.

## Releases

1. Update the version in `Cargo.toml` (and `Cargo.lock` with `cargo build`),
   `CHANGELOG.md`, and add `docs/release-notes/v<version>.md` whose first
   line is the release title.
2. Merge to `main` through a pull request with CI passing.
3. Tag the merge commit `v<version>` and push the tag. The release workflow
   builds, tests and packages Linux and Windows archives, verifies a clean
   install, and publishes the GitHub release with `SHA256SUMS`. It refuses
   to overwrite an existing release.

## License

By contributing, you agree that your contributions are licensed under
GPL-3.0-or-later, the license of the project.
