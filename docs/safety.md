# Safety

This page describes which classes of bugs the Vanta 0.2 compiler rejects or
catches at run time, and how that compares with C, C++, Rust and Go on the
same small programs. The comparison suite is in [`safety/`](https://github.com/AnimatedGTVR/Vanta/tree/main/safety); run it
with `python3 safety/run.py`, which regenerates
[`safety/RESULTS.md`](https://github.com/AnimatedGTVR/Vanta/blob/main/safety/RESULTS.md).

## What Vanta checks

In code outside `unsafe` blocks:

| bug class | how Vanta handles it | diagnostic |
|---|---|---|
| use after move / free | rejected: values that own resources are affine, and the move checker is flow-sensitive | `V0315` |
| double free | rejected (a second drop needs a second owner, which a move prevents) | `V0315` |
| dangling reference | rejected: views (`str`, `span`, `ref`) cannot outlive the value they borrow | `V0302` |
| iterator invalidation | rejected: a collection is frozen while it is being iterated | `V0309` |
| mutable aliasing | rejected: a `mut` argument cannot alias another argument | `V0307` |
| uninitialized read | rejected: definite assignment (arrays without a value are zero-filled) | `V0317` |
| null dereference | no null: absence is an optional (`T?`) that must be checked | `V0204` |
| data race on a local | rejected: a spawned task cannot borrow a value mutably | `V0703` |
| out-of-bounds index | run-time check, panics | panic, exit 101 |
| integer overflow | run-time check in all profiles, panics | panic, exit 101 |
| lossy integer cast | `as` between integers is checked, panics if the value does not fit | panic, exit 101 |
| division by zero | run-time check, panics | panic, exit 101 |

Overflow, bounds and cast checks stay on in `--release` builds. They cost
time in tight loops (see the collatz benchmark in
[benchmarks.md](benchmarks.md)). Where wrapping is intended, the operators
`+%`, `-%` and `*%` wrap instead of checking. There is no switch to turn the
checks off for a whole program.

## What Vanta does not check

Inside `unsafe` blocks the programmer is responsible, and the compiler does
not verify:

- raw pointer (`ptr[T]`) dereferences, arithmetic and indexing;
- memory from `memory.alloc`, which is untracked (freeing it twice or using it
  after `memory.free` is undefined behavior);
- `extern` calls into C, and the types declared for them;
- values shared between tasks through raw pointers or `std.sync`
  primitives. Passing a value read-only to several tasks is allowed; the
  compiler checks that no task borrows it mutably, but it does not prove
  that a `Mutex` actually guards the data it is meant to protect.

There are also known gaps in safe code, listed in
[limitations.md](limitations.md). The most important: the borrow checker is
lexical (no lifetime annotations), so some correct programs are rejected,
and stack overflow from deep recursion is not caught (the program is killed
by the operating system).

So Vanta 0.2 is memory-safe for programs that do not use `unsafe`, within the
limits above. It has no formal proof, has been tested with the test suites,
fuzzing of the compiler front end, and AddressSanitizer/UndefinedBehaviorSanitizer
runs of the generated code (`scripts/sanitize.sh`), not with an independent
audit.

## The comparison

Each case is one small program per language that contains the bug in the
most direct form the language allows. All programs are compiled with the
usual release settings (`gcc -O2`, `g++ -O2`, `rustc -O`, `go build`,
`vanta build --release`). The results from `safety/RESULTS.md`, 2026-12-23,
on Linux x86-64:

| case | C | C++ | Rust | Go | Vanta |
|---|---|---|---|---|---|
| out of bounds | runs (wrong value) | runs (wrong value) | run-time stop | run-time stop | run-time stop |
| integer overflow | runs (wraps) | runs (wraps) | runs (wraps) | runs (wraps) | run-time stop |
| invalid cast | runs (truncates) | runs (truncates) | runs (truncates) | runs (truncates) | run-time stop |
| use after free | runs (garbage) | runs | compile error | runs (GC: safe) | compile error |
| double free | runs | runs | compile error | runs (GC: safe) | compile error |
| dangling reference | runs | runs (garbage) | compile error | runs (GC: safe) | compile error |
| null dereference | crash (SIGSEGV) | runs | compile error | run-time stop | compile error |
| uninitialized read | runs | runs | compile error | runs (zero value) | compile error |
| data race | runs | runs | compile error | runs (lost updates) | compile error |
| iterator invalidation | runs (garbage) | runs | compile error | runs | compile error |

Notes:

- **Integer overflow and casts**: Rust checks overflow in debug builds and
  wraps in release builds by default; `as` truncates by design in Rust, C,
  C++ and Go. Vanta checks both in every profile. This is a different trade-off,
  not a stronger type system: Rust's `checked_*`, `try_from` and
  `overflow-checks = true` give the same behavior on request.
- **Go**: rows marked "GC: safe" run without memory corruption because the
  garbage collector keeps the memory alive. Go's zero values make the
  uninitialized read well-defined.
- **C and C++**: "runs" means the bug went undetected. The printed values
  come from undefined behavior and change with the compiler, flags and
  platform. Sanitizers (`-fsanitize=address,undefined`) catch most of these
  cases at run time, at a large cost in speed.
- The programs are deliberately small. They show which mechanism catches a
  bug, not how often a language catches bugs in real programs.
