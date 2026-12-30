# Benchmarks

Five small programs, each written in Vanta, C, C++, Rust and Go, live in
[`benchmarks/`](https://github.com/AnimatedGTVR/Vanta/tree/main/benchmarks). `python3 benchmarks/run.py` builds every
version with release settings, checks that every output matches the C
version, runs each program several times and writes a Markdown and a JSON
table to `benchmarks/results/`.

| benchmark | what it measures |
|---|---|
| `fib` | naive recursive Fibonacci of 42: function calls |
| `sieve` | sieve of Eratosthenes up to 20 million on the heap: memory traffic, bounds checks |
| `nbody` | 50 million steps of a 5-body simulation: floating point |
| `mandelbrot` | Mandelbrot set escape counts: floating point in nested loops |
| `collatz` | longest Collatz chain below a bound: 64-bit integer arithmetic |

Build settings: C and C++ `-O3 -flto`; Rust `opt-level=3`, `lto="fat"`,
`codegen-units=1`, `panic="abort"`; Go default `go build`; Vanta
`vanta build --release` (which passes `-O3 -flto` to the C compiler and
keeps its overflow and bounds checks).

Zig and C3 are part of the planned comparison, but neither was installed on
the measurement machine, so they were not measured. The harness reports
them as "not installed" instead of guessing.

## Results

Measured 2026-12-24 on an Intel Core i7-13700F (8 performance + 8 efficiency
cores, 24 threads), Linux 7.3, median of 5 runs, wall time in seconds, lower
is better. Runs were not pinned to a core type, so differences under about
5 % are noise.

**Vanta and C/C++ built with GCC 16.2** ([raw](https://github.com/AnimatedGTVR/Vanta/tree/main/benchmarks/results/gcc)):

| benchmark | Vanta | C | C++ | Rust 1.100 | Go 1.27 |
|---|---|---|---|---|---|
| collatz | 0.617 | 0.318 | 0.319 | 0.401 | 0.592 |
| fib | 0.024 (see below) | 0.320 | 0.299 | 0.598 | 1.084 |
| mandelbrot | 0.954 | 0.968 | 0.979 | 0.947 | 0.986 |
| nbody | 2.178 | 1.986 | 2.096 | 1.716 | 5.642 |
| sieve | 0.060 | 0.070 | 0.077 | 0.076 | 0.066 |

**Vanta and C/C++ built with Clang 23.1** ([raw](https://github.com/AnimatedGTVR/Vanta/tree/main/benchmarks/results/clang)):

| benchmark | Vanta | C | C++ | Rust 1.100 | Go 1.27 |
|---|---|---|---|---|---|
| collatz | 0.564 | 0.397 | 0.401 | 0.411 | 0.600 |
| fib | 1.034 | 0.635 | 0.658 | 0.618 | 1.131 |
| mandelbrot | 1.710 | 1.732 | 1.735 | 0.975 | 1.034 |
| nbody | 1.498 | 1.505 | 1.498 | 1.737 | 5.934 |
| sieve | 0.075 | 0.073 | 0.074 | 0.068 | 0.067 |

## Reading the numbers

- **Vanta's speed is mostly the speed of the C compiler it uses.** Vanta
  generates C, so for floating-point code (`mandelbrot`, `nbody`) Vanta
  tracks C and C++ built with the same compiler closely. The large
  differences between the two tables in those rows come from GCC and Clang,
  not from the languages.
- **Checked arithmetic costs time.** `collatz` is integer arithmetic in a
  tight loop; Vanta checks every addition and multiplication for overflow and
  is 1.4 to 1.9 times slower than C there. C, C++, Go and Rust's release
  profile wrap silently instead.
- **The GCC `fib` result is not a fair win.** With GCC, Vanta's `fib` takes
  0.024 s against C's 0.32 s. The reason is that Vanta's checked addition
  happens to let GCC transform the recursion into a much cheaper form, which
  it does not do for the plain C version. The same effect appears in plain C:
  [`benchmarks/notes/fib_checked.c`](https://github.com/AnimatedGTVR/Vanta/blob/main/benchmarks/notes/fib_checked.c), the C
  program with the same `__builtin_add_overflow` check, takes about 0.02 s
  with GCC, while
  [`fib_plain.c`](https://github.com/AnimatedGTVR/Vanta/blob/main/benchmarks/notes/fib_plain.c) takes 0.28 s. With Clang,
  Vanta's `fib` is 1.6 times slower than C. Treat this row as a quirk of
  one optimizer, not as evidence that Vanta is faster.
- **Sieve** is close across all languages because it is limited by memory
  bandwidth, which hides the cost of Vanta's bounds checks.

There is no claim in this repository that Vanta is faster than C, C++,
Rust or Go in general. These five programs are microbenchmarks; they show
that the generated code has no hidden runtime overhead beyond the checks
described in [safety.md](safety.md), and where those checks cost time.

## Reproducing

```sh
cargo build --release
python3 benchmarks/run.py --runs 5                     # all, with cc/c++
CC=clang CXX=clang++ VANTA_CC=clang python3 benchmarks/run.py --runs 5 --out benchmarks/results/clang
python3 benchmarks/run.py fib nbody                    # a subset
```

The harness needs the compilers for the languages you want to compare on
`PATH` (`cc`/`c++` or `CC`/`CXX`, `cargo`, `go`); a missing toolchain is
skipped and reported. `VANTA` selects the `vanta` binary (default: the
newest build in `target/`). An output that does not match the C version
(numbers are compared to 9 significant digits) is marked `wrong-output` in
the table.
