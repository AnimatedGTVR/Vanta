# Changelog

All notable changes to Vanta. Versions follow [semantic versioning](https://semver.org);
before 1.0, minor versions may change the language.

## Unreleased

Vanta 0.30 groundwork: `int` (`i64`), `float` (`f64`), and `string` (`str`)
are readable type names, and `using` accepts module imports with selective
names and aliases. Project dependency declarations and run confirmation are
still planned. The book now covers the planned Modularity Add-on and ModuPak
integration.

### Added

- Constants can call functions: `const TABLE = build_table()`. The function
  runs at compile time, with local variables, loops, `match`, arrays,
  structures and recursion; the result is stored in the program. Functions
  that do I/O, allocate, call C or use `unsafe` code are rejected (V0403),
  and the error shows the chain of calls that led there. Local `const`s are
  stored as computed values too.
- A constant can refer to a constant declared after it; two constants that
  need each other are reported (V0403).
- `match` on a temporary moves the payload into `some(v)`, `ok(v)` and
  `err(e)` bindings: `match make() [ ok(v): keep(v) ... ]` no longer needs
  `unwrap`.
- `vanta lsp`: hover (signatures, `///` docs, keyword explanations),
  completion (names, keywords, members after `.`, modules after `use std.`)
  and go to definition into imported modules and the standard library.
- A browser playground on the website: the compiler built to WebAssembly
  (`playground/`) checks, formats and shows the C of a program as you type,
  and runs it: the C is compiled in the page by wcc
  ([xcc](https://github.com/tyfkda/xcc)) and run as WebAssembly.
- The runtime has a browser mode (`VT_WEB`): an in-memory `std.fs`, tasks and
  parallel loops on one thread, and errors for processes and the network.
- `VT_PORTABLE`: generated C and the runtime work with smaller C compilers
  (no `__int128`, overflow builtins, asm labels or `_Static_assert`).
- New modules: `std.json` (parse, look up, build and write JSON) and
  `std.random` (seeded and OS-seeded generators, `int`, `float`, `shuffle`,
  `secure_bytes`).
- `std.time.DateTime`: UTC dates and times from Unix time, `format`
  (`%Y-%m-%d`, month and weekday names, ...), ISO 8601 `parse`, `weekday`,
  `add_days`, `add_months`, comparisons.
- `std.fs`: `list_dir`, `list_paths`, `metadata`/`link_metadata`
  (kind, size, modification time, read-only), `file_size`, `copy_file`,
  `remove_dir_all` (does not follow links), and `File.seek`, `seek_end`,
  `position`.
- `std.process.output` and `output_with_input`: run a program and collect
  what it prints.
- `std.io.read_all` and `std.io.Writer` (buffered output).
- `std.strings`: `before`, `after`, `strip_prefix`, `strip_suffix`,
  `pad_start`, `pad_end`, `is_alnum`, `parse_int_radix`.
- Types can contain lists of themselves (`enum Tree [ Node(List[Tree]) ]`).
- The VS Code extension starts the language server, has `vanta.path` and
  **Vanta: Restart Language Server**, and is attached to each release as
  `vanta-vscode-<version>.vsix`.

### Fixed

- `while (true)` with a `break` inside a `match` arm no longer warns that the
  code after the loop is unreachable.
- A `match` statement whose arms all return now counts as returning (no
  false "can reach its end without returning" error).
- `each ref` over a pattern binding (`when (v is List(items)) [ each ref x
  in items [ return ref x ] ]`) can return the element reference.
- `call().field is Pattern` no longer produces C that does not compile.
- An owning local declared inside a value-producing `match` arm was not freed
  when the arm yielded its value.

## 0.2.0 — 2026-12-30

Release notes: [docs/release-notes/v0.2.0.md](docs/release-notes/v0.2.0.md).

### Changed (breaking)

- Locals are immutable unless declared with `mut`: `mut count = 0`,
  `mut total: i64 = 0`. `x = value` and `x: T = value` declare locals that
  cannot be assigned, changed with `+=`, passed to a `mut` parameter, or have
  `mut self` methods called on them (V0308). A local declared without a value
  (`x: T`, `buf: u8[64]`) can still be assigned.
- A declaration cannot reuse the name of a local visible from an enclosing
  block (V0504); there is no shadowing.
- `ask` is a keyword.

### Added

- `ask expr else [ ... ]`: handle a failure where it happens; the handler sees
  the failure as `error` and leaves or gives a replacement value with `yield`.
  Value blocks may now end with `break` or `continue`.
- Ordered rule functions: `when cond: value` lines after a signature, ending
  with `else: value`.
- Warning V0006 for a `mut` local that never changes.
- An mdBook edition of the documentation (`book.toml`; `mdbook build`).

### Updated

- The standard library, bundled packages, examples, benchmarks and tests use
  `mut` where a local changes.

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
