# Roadmap

## Vanta 0.30 direction

The first simple type names and `using` spelling are available on `main`.
The remaining work is tracked on the [v0.30 work page](v0.30.md): project-wide
`use` dependencies, script and folder `using` imports, run confirmation for
missing packages, simpler constructors and collections, iteration and string
interpolation, and a path toward a self-hosted compiler. The existing package
manager already supports caching, exact lockfiles and offline builds; the VS
Code extension already supports highlighting and the LSP.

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
- **Standard library**: IPv6 and UDP, time zones, an HTTP client, and
  streaming process pipes.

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
