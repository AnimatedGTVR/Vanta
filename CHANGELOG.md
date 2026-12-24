# Changelog

All notable changes to Vanta. Versions follow [semantic versioning](https://semver.org);
before 1.0, minor versions may change the language.

## 0.1.0 — 2026-12-24

The first official release, a complete remake of the earlier prototype.
Release notes: [docs/release-notes/v0.1.0.md](docs/release-notes/v0.1.0.md).

### Added

- New syntax and `.va` source files: `[ ]` blocks, `( )` calls, `:` types,
  `->` returns, no braces, no required semicolons, no significant indentation.
- Type system: fixed-size integers, floats, `bool`, `char`, `str` and
  `String`, arrays, spans, pointers, structs, enums with payloads, optionals,
  results, generics with type and const parameters, interfaces with static
  and `dyn` dispatch, aliases, distinct types, visibility
  (`public`/`internal`/private).
- Ownership: affine resource types, borrow-by-default parameters, `mut` and
  `own` modes, view provenance, `claim`, definite assignment, task borrow
  rules; run-time bounds, overflow and cast checks.
- `with` composition, `region` blocks with outputs, `by` tactics (`inline`,
  `noinline`, `hot`, `cold`, `unroll`, `simd`, `parallel`, `reduce`; `fuse`
  is accepted with a warning).
- Errors as values (`-> T ! E`, `try`, `fail`), including from `main`;
  `require`/`ensure` contracts; `compile` blocks and compile-time asserts.
- `spawn`/`await` tasks, `unsafe` blocks, `extern` C functions and exported
  symbols, freestanding builds.
- Ahead-of-time compiler with a C11 backend (GCC or Clang), build profiles,
  cross-compilation from Linux to Windows, executables and static/shared
  libraries.
- Standard library: 19 modules (see `stdlib/STATUS.md`).
- Package manager with `vanta.toml`/`vanta.lock`, path/git/registry
  dependencies, checksums, offline mode, vendoring, private registries and
  the bundled source library.
- Test runner, formatter, documentation generator, language server, terminal
  UI, VS Code and Vim syntax support.
- Ten examples, benchmarks against C, C++, Rust and Go, a safety comparison
  suite, Linux and Windows CI, release packaging and install scripts.

### Removed

- The prototype language and its `.vanta` files. The prototype remains
  available in the git history (the last prototype commit is `a9f7a43`).
