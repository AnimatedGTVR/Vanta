# Known limitations of Vanta 0.2

This is the first release. Everything below is a known gap, not a hidden
one; most are listed again in the [roadmap](roadmap.md). If you hit
something that is not on this page, please open an issue.

## Compiler and backend

- **The backend generates C.** Vanta compiles to C11 (with GNU extensions)
  and calls GCC or Clang. You need one of them installed. There is no
  built-in code generator yet.
- **MSVC is not supported.** On Windows, use MinGW-w64 GCC or Clang. The MSVC
  compiler `cl.exe` does not accept the generated C. Clang targeting the
  MSVC ABI is detected and built without link-time optimization, but CI tests
  only MinGW-w64 GCC.
- **Whole-program compilation.** Every build compiles the program and its
  dependencies as one C file. Unchanged builds are skipped through content
  hashes, but there is no incremental compilation of single modules; large
  programs rebuild fully after any change.
- **Debugging goes through C.** The C file carries `#line` directives, so
  `gdb`/`lldb` show Vanta source lines, but variables have mangled C names
  and there is no Vanta-aware debugger support.
- **Targets**: x86-64 Linux, x86-64 Windows and x86-64 freestanding. Other
  architectures may work with a suitable C compiler but are not tested.
- **Windows is tested in CI only.** The Windows build and every native test
  run on GitHub's Windows runners for each change; no development happened on
  a Windows machine.

## Language

- **Compile-time function calls are limited.** A constant can call a
  function, but the function cannot do I/O, allocate, call C, use `unsafe`
  code, references, optionals or results (`V0403`). Array sizes in types
  (`u8[N]`) cannot call functions; use a constant: `const N = f()` and
  `u8[N]` inside a function body.
- **`when` and `unsafe` are statements**, not expressions. Use `match` or a
  value block for a conditional value.
- **Result types cannot be parameter types.** `-> T ! E` is allowed in
  return position only. Unwrap or handle the result before passing it on.
- **Most pattern bindings borrow.** Only `some(v)`, `ok(v)` and `err(e)` on a
  temporary (`match make() [ ... ]`) move the payload into the binding. Matching
  a variable, a variant with fields or an arm with a guard binds by reference,
  so an owned payload cannot be moved out there. Use `r.unwrap()` (which moves)
  after checking `r is ok(_)`, or `try`.
- **The borrow checker is lexical.** There are no lifetime annotations: a
  function can return a view only of its parameters, and a view stored in a
  struct ties the struct to the scope of the borrowed value. Some correct
  programs are rejected.
- **No closures or function values that capture.** Function pointers to
  top-level functions exist; anonymous functions do not.
- **Exhaustiveness checking does not look inside nested patterns.** Arms
  such as `err(TooLarge(n))` and `err(Missing)` that together cover every
  error still need an `err(_)` arm. This rejects correct code; it never
  accepts a non-exhaustive `match`.
- **Interfaces cannot declare `static func` members** in a usable way.
- **A violated type requirement (`V0405`) points at the `require` clause**,
  not at the use of the type that violates it.
- **The `fuse` tactic is not implemented.** It is accepted and reported with
  warning `V0612`; the region runs as written. Other tactics are hints to
  the C compiler (`inline`, `cold`, `unroll`, `simd`) or implemented by
  Vanta (`parallel`, `reduce`); see [spec.md](spec.md).
- **Overflow, bounds and cast checks stay on in release builds.** The
  wrapping operators `+%`, `-%` and `*%` avoid the overflow check where it is
  written; there is no switch to disable checks globally.

## Safety

- **Code inside `unsafe` is not checked**: raw pointers, `memory.alloc`,
  `extern` calls. See [safety.md](safety.md).
- **No data-race proof for shared state.** Spawned tasks cannot borrow
  values mutably, but data shared through raw pointers or `std.sync` is not
  verified; the compiler does not check that a `Mutex` guards its data.
- **Stack overflow is not detected.** Deep recursion ends the process with a
  segmentation fault (Linux) or `STATUS_STACK_OVERFLOW` (Windows) instead of
  a panic message.

## Standard library

The library is small. Notable gaps: no directory listing, no file metadata,
no process output capture, no IPv6 or UDP, ASCII-only case conversion, no
date formatting, and no buffered I/O. The full list per module is in
[`stdlib/STATUS.md`](https://github.com/AnimatedGTVR/Vanta/blob/main/stdlib/STATUS.md).

## Packages

- **There is no public online registry.** Packages come from the bundled
  source library (`srclib`), local paths, git repositories, or a private
  registry you host (a directory or git repository; protocol in
  [cli.md](cli.md)). `vanta search` searches only those.
- **No build scripts.** Packages cannot run code at build time, by design:
  installing a dependency never executes it. Native libraries are linked
  by name through `link` in `[target.<os>]` sections of `vanta.toml`.

## Tools

- **The language server works from source text** for hover, completion and
  go to definition: member completion after a variable depends on its
  declaration naming the type. There is no rename or find references.
- **The formatter preserves your line breaks.** It normalizes indentation
  and spacing but does not wrap long lines.
- **The TUI is optional**: it is included in the release binaries (Cargo
  feature `tui`, on by default) and needs an interactive terminal.
