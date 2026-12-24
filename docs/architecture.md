# Compiler architecture

This page describes how the Vanta 0.1 compiler is built, for people who want
to read or change it. The compiler is one Rust crate (about 27,000 lines)
plus a small C runtime. Its only dependencies are `ratatui` and `crossterm`,
used by the optional `tui` feature.

## Pipeline

```text
 .va files
    |  lexer            src/syntax/lexer.rs, token.rs
    v
 tokens
    |  parser           src/syntax/parser.rs
    v
 AST                    src/syntax/ast.rs
    |  loader           src/sema/load.rs        follows `use`, loads std.core
    v
 modules
    |  collector        src/sema/collect.rs     declarations, types, impls, tactics
    v
 program skeleton
    |  body checker     src/sema/check/         types, mutability, claims, views, regions
    v
 typed IR (TIR)         src/sema/tir.rs
    |  move checker     src/sema/own.rs         use after move, drop flags
    v
 checked program
    |  C generator      src/codegen/            one C11 translation unit
    v
 build/.../obj/<name>.c
    |  C compiler       src/build.rs            gcc or clang, runtime cached separately
    v
 executable, library or object file
```

`vanta check` stops after the move checker. All diagnostics are produced
before any C is written; the C compiler is not expected to report errors
(when it does, `vanta` prints V0901, which is a compiler bug).

**There is no machine-code backend in 0.1.** Code generation, optimization,
register allocation and linking are done by the C compiler. The C output
uses GNU extensions (statement expressions, `__builtin_*_overflow`, `asm`
labels, `#pragma GCC unroll`), so only gcc and clang are supported. MSVC
`cl.exe` is not.

## Source map

| Path | Lines | Responsibility |
|---|---|---|
| `src/main.rs`, `src/lib.rs` | | entry point; module list |
| `src/cli.rs` | 530 | argument parsing, command dispatch, help text |
| `src/term.rs` | 350 | colors, Unicode detection, status-line output, JSON events |
| `src/diag.rs` | 360 | the `Diagnostic` type and its text and JSON rendering |
| `src/paths.rs` | 80 | finding the toolchain root (`VANTA_ROOT`) and user home |
| `src/syntax/token.rs` | 350 | token kinds, keyword table, spans |
| `src/syntax/lexer.rs` | 560 | tokens with "joined" and "line break before" flags |
| `src/syntax/parser.rs` | 1740 | recursive-descent parser with Pratt expression parsing |
| `src/syntax/ast.rs` | 540 | untyped syntax tree |
| `src/sema/mod.rs` | 500 | `Program`, the analysis driver, entry point checks |
| `src/sema/load.rs` | 190 | module search and loading |
| `src/sema/collect.rs` | 1910 | declarations, type resolution, generics, impls, tactic validation |
| `src/sema/types.rs` | 390 | interned types (`TyId`), substitution |
| `src/sema/check/mod.rs` | 940 | function bodies, scopes, views and borrows |
| `src/sema/check/stmt.rs` | 1540 | statements, loops, regions, claims, `defer` |
| `src/sema/check/expr.rs` | 1450 | expressions, operators, conversions |
| `src/sema/check/call.rs` | 1100 | calls, methods, built-ins, generic inference, `spawn` |
| `src/sema/tir.rs` | 520 | typed IR definitions |
| `src/sema/own.rs` | 380 | move checking (dataflow) |
| `src/sema/consteval.rs` | 300 | constant evaluation |
| `src/sema/layout.rs` | 210 | sizes, alignment, field order |
| `src/codegen/mod.rs` | 910 | C types, drop glue, vtables, instance queue, program entry |
| `src/codegen/func.rs` | 2130 | function bodies, cleanup, loops, regions, parallel outlining, runtime checks |
| `src/build.rs` | 490 | C compiler discovery, flags, build cache, linking |
| `src/fmt.rs` | 410 | formatter |
| `src/doc.rs` | 370 | HTML documentation generator |
| `src/lsp.rs` | 670 | language server |
| `src/tui.rs` | 210 | interactive terminal view (feature `tui`) |
| `src/pkg/` | 6900 | package manager: manifest, TOML parser, semver, resolver, lock file, git, registries, SHA-256 |
| `runtime/vanta_rt.h` | 190 | inline helpers used by generated code |
| `runtime/vanta_rt.c` | 1440 | runtime library |
| `stdlib/*.va` | | the standard library, written in Vanta |

## Front end

### Lexer

The lexer records two flags on every token: whether it touches the previous
token (`joined`) and whether a line break precedes it. The parser uses
`joined` to tell `a[i]` (index) from `a [ ... ]` (block), and the line-break
flag to end statements. No semicolon insertion pass exists; the parser asks
"is there a line break before this token?" where a statement could end.
Inside `( )` and array literals the parser ignores line breaks.

### Parser

A hand-written recursive-descent parser. Expressions use precedence climbing
(`binary_rest` with the table in `binop_info`). Error recovery skips to the
next item, so one file can report several syntax errors. The parser depth is
limited to protect against stack overflow on malformed input.

### Loader

Starting from the entry file, the loader parses every module named by `use`,
breadth first. Module paths map to `<root>/a/b.va` or a directory
`<root>/a/b/`, where the roots are the project's `src/`, the standard library
(`std.*`) and each dependency's `src/` (the dependency's package name is the
first path component). `std.core` is always loaded and its public names are
in scope everywhere.

### Collector

The collector walks all items of all modules and builds the program
skeleton: type definitions (`AdtDef`), functions, interfaces, impls,
constants and globals. It resolves type expressions to interned `TyId`s,
checks generic bounds and type-level `require` clauses, computes which types
need drop, which are views, and validates tactics.

Types are interned in `src/sema/types.rs`: each distinct type is stored once
and compared by id. Generic types are `Adt(id, args)`; generic parameters are
`Param(n)` until substituted.

### Body checker

`src/sema/check/` lowers each function body to TIR. Along the way it:

* infers local types and inserts implicit conversions;
* resolves method calls, interface methods, properties and component
  promotion;
* infers generic arguments;
* enforces parameter modes, `claim`, and the exclusivity of `mut` arguments;
* tracks views lexically: every view-typed local records the places it
  borrows from (its provenance); the checker rejects moves and writes of a
  borrowed place while the view is in scope, and views that escape their
  source's scope;
* checks region and tactic rules (V06xx) and `spawn` arguments (V07xx);
* checks exhaustiveness of `match`.

### Typed IR

`src/sema/tir.rs` defines the TIR: every expression has a type, every name is
resolved to a local, function, constant or global, and conversions,
auto-wrapping into optionals and results, and method receivers are explicit.
Generic functions remain generic in TIR.

### Move checker

`src/sema/own.rs` is a forward dataflow analysis over the TIR of each
function. The state maps each owning local to "live", "moved" or "maybe
moved". Loops are iterated until the state stops changing (with a cap), so a
move in one iteration is seen by the next. It reports V0315 (use after
move), V0316 (moving inside `defer`) and V0317 (use before assignment), and
records which locals need a runtime drop flag because they are moved on only
some paths.

Known gap: the `continue` statement discards the dataflow state instead of
merging it into the loop head, so moves before `continue` are lost (see
[memory.md](memory.md#what-vanta-does-not-guarantee-in-01)).

## Back end

### Monomorphization

Code generation starts from `main` (or every `export` function and test) and
keeps a queue of function instances: a function plus concrete generic
arguments. Generating a body may enqueue more instances. Each instance gets a
unique C name such as `vt_main_add_2`. Types are emitted on demand, in
dependency order.

### Generated C

Each function becomes a `static` C function. All locals are declared at the
top. Arithmetic goes through checked helpers from `vanta_rt.h`, and `#line`
directives point C diagnostics and debuggers at the `.va` source. For

<!-- skip -->
```vanta
func add(a: i32, b: i32) -> i32 = a + b
```

the generated C is:

```c
static int32_t vt_main_add_2(int32_t p0_a, int32_t p1_b) {
    int32_t vt_ret;
#line 1 "/home/user/add.va"
    vt_ret = vt_add_i32(p0_a, p1_b, __FILE__, __LINE__);
    return vt_ret;
    vt_panic_unreachable(__FILE__, __LINE__);
}
```

`vt_add_i32` uses `__builtin_add_overflow` and calls the panic handler with
the file and line on overflow. Bounds checks, range checks for `as`, `char`
validation and `str` boundary checks work the same way.

Representation choices:

| Vanta | C |
|---|---|
| primitives | `<stdint.h>` types, `bool`, `float`, `double` |
| `str` | `vt_str` (`const uint8_t *ptr; size_t len`) |
| `span[T]` | a struct with pointer and length, one per element type |
| `T[N]` | a struct wrapping a C array, so arrays are values |
| `T?` | a struct with the value and a `some` flag |
| `T ! E` | a struct with a tag and a union of value and error |
| structures | C structs, fields sorted by alignment unless `extern type` |
| enums without payloads | the integer representation type |
| enums with payloads | a tag and a union |
| `dyn[I]` | data pointer and vtable pointer; one static vtable per (type, interface) |
| `func(...) -> R` | a C function pointer |
| `void` results | `vt_unit` |

`src/sema/layout.rs` computes sizes and alignment with the same rules the
generator uses for struct field order; `sizeof` and `alignof` in Vanta code
come from it. In 0.1 the generated C does not contain static assertions that
cross-check this layout against the C compiler's.

### Drop glue

For each type that needs drop, the generator emits a drop function
(`vt_drop<N>`): it calls `deinit` if there is one, then drops the fields in
reverse order, then the components. Enum drop glue switches on the tag.
Function bodies call drop glue at the end of each block in reverse
declaration order and before every early exit, guarded by a drop flag when
the move checker requested one. `defer` blocks are emitted inline at each
exit, interleaved with the drops.

### Regions and tactics

* `simd` becomes `#pragma omp simd` (with `reduction(op:acc)` when `reduce`
  is given) before the loop. The C compiler is called with
  `-fopenmp-simd`, which enables the pragma without the OpenMP runtime.
* `unroll(n)` becomes `#pragma GCC unroll n`.
* `inline`, `noinline`, `hot` and `cold` become GCC attributes.
* `parallel` outlines the loop body into a worker function taking a context
  struct (the outer locals it reads, by pointer) and a sub-range, and calls
  `vt_parallel_for` from the runtime. With `reduce`, each worker keeps its
  own accumulator and the results are combined after the join.
* `fuse` is accepted and ignored (warning V0612).

### Runtime

`runtime/vanta_rt.c` is compiled once per C compiler and flag set and linked
into every hosted program. It provides:

* panics (`vt_panic*`): message, location, exit status 101;
* memory (`vt_alloc`, `vt_realloc`, `vt_free`, `vt_copy`) over `malloc`;
* UTF-8 validation and decoding, float formatting (shortest round trip);
* threads and tasks over pthreads or Win32 threads, `vt_parallel_for`;
* command-line arguments (`vt_arg_count`, `vt_arg`), `vt_exit`;
* the test runner `main` (`--list`, `--run N`, one process per test).

Freestanding builds do not link the runtime; panics execute a trap, and any
allocation becomes an undefined reference the host must provide.

The standard library (`stdlib/*.va`) is ordinary Vanta code. It reaches the
operating system through `extern` functions declared in
`stdlib/platform/linux.va` and `stdlib/platform/windows.va`.

## Build driver and cache

`src/build.rs` finds the C compiler, computes flags from the profile and
target, and writes the generated C to `build/<target>/<profile>/obj/`. The
cache key is a SHA-256 hash over the compiler path and version, the flags,
the link libraries, the output kind, the runtime sources and the generated
C. If the stamp file matches, nothing is rebuilt (`(up to date)`). The
runtime object is cached as `vanta_rt-<hash>.o` and compiled in parallel
with the program.

## Package manager

`src/pkg/` implements `vanta.toml` parsing (with its own TOML parser),
semantic-version requirements, a breadth-first resolver that restarts with a
pinned version when it finds a conflict, `vanta.lock`, git
fetching (through the `git` command), registry indexes, vendoring and
SHA-256 verification. The build calls the resolver first (`Resolving
dependencies`) to get the source root of every dependency for the loader.

## Language server

`src/lsp.rs` speaks JSON-RPC over standard input and output (with its own
small JSON code). On each change it runs the front end and the checkers on
the open file and publishes diagnostics. It also answers document symbols,
formatting and same-file go-to-definition. Hover and completion are not
implemented.

## Tests

| Location | What it tests |
|---|---|
| `tests/compiler/run/*.va` | programs that must run; `//> text` lines are expected output, `//? exit N` the status |
| `tests/compiler/fail/*.va` | programs that must be rejected with exactly the `//! Vnnnn` codes listed |
| `tests/compiler/panic/*.va` | programs that must panic with the `//! panic: text` message |
| `tests/golden.rs` | runs the three folders above |
| `tests/examples.rs` | builds and runs every program in `examples/` and compares with `expected_output.txt` |
| `tests/malformed.rs` | parser robustness on broken input |
| `tests/cli.rs`, `tests/pkg.rs` | command-line and package-manager behavior |
| `tests/stdlib/` | a Vanta project with tests for the standard library (`vanta test`) |

Run them with `cargo test`. They need gcc or clang.

## Where to start contributing

| You want to | Start in |
|---|---|
| fix a wrong or confusing error message | the `self.err("Vnnnn", ...)` call (grep the code), then add a case to `tests/compiler/fail/` |
| fix a bug in generated code | `src/codegen/func.rs`; reproduce with `vanta build --emit-c`; add a case to `tests/compiler/run/` |
| add a built-in function or method | `src/sema/check/call.rs` (`Builtin`) and the matching case in `src/codegen/func.rs` |
| add a tactic | `src/sema/collect.rs` (validation) and `src/codegen/func.rs` (lowering) |
| improve move checking | `src/sema/own.rs` (the `continue` gap is a good first fix) |
| extend the standard library | `stdlib/*.va` and `stdlib/STATUS.md`; tests in `tests/stdlib/` |
| add an LSP feature | `src/lsp.rs` |
| add a diagnostic | pick the next free number in its group (see [diagnostics.md](diagnostics.md)) |
