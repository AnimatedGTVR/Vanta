# Roadmap

Plans, not promises. Version 0.2.0 is the current release; everything here is
**not implemented** unless it says otherwise. What exists today is described
in the [specification](spec.md) and its gaps in [limitations.md](limitations.md).

## 0.3

- **More compile-time evaluation**: allocation (`String`, `List`) and
  results in functions called from constants.
- **The `fuse` tactic**: merging consecutive loops over the same range in a
  region (accepted with warning `V0612` today).
- **Moving out of more patterns**: enum variants with fields and matched
  variables, not only `some`/`ok`/`err` on temporaries.
- **Result values as parameters and fields.**
- **Saturating arithmetic** and unchecked indexing in `unsafe` code
  (wrapping `+%`, `-%`, `*%` exist today).
- **Language server**: rename, find references, and completion that uses
  the type checker.
- **Standard library**: directory listing and file metadata, process output
  capture, buffered I/O, IPv6 and UDP, date and time formatting.

## Later

- **A native backend** alongside the C backend, starting with x86-64, for
  faster debug builds and no C compiler requirement.
- **Incremental compilation** per module.
- **More targets**: AArch64 Linux, macOS, WebAssembly.
- **MSVC** (`cl.exe`) as a C backend on Windows.
- **Closures** that capture by borrow or by move.
- **A public package registry.** The protocol for registries exists (see
  [cli.md](cli.md)); a hosted public instance does not. It will be announced
  when it is deployed.
- **Async I/O** on top of tasks, still without a mandatory runtime.
- **A formal description of the ownership rules** and an independent
  review of the checker.

## Not planned

- A garbage collector.
- Significant indentation or braces.
- Implicit numeric conversions.
- Build scripts that run when a dependency is installed.
