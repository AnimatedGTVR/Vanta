# Examples

The `examples/` directory holds ten complete projects. Each has a
`vanta.toml`, its source in `src/main.va`, and an `expected_output.txt` that
the test suite (`tests/examples.rs`) compares against the real output.

| Example | What it shows | Main features | Lines |
|---|---|---|---|
| [hello](#hello) | the smallest program | `module`, `use`, `main` | 9 |
| [calculator](#calculator) | a recursive-descent expression evaluator | structs with `str` fields, enums with payloads, `-> T ! E`, `try`, `fail`, `match` | 135 |
| [file_reader](#file_reader) | line, word and byte counts of a file | `std.fs`, `std.env`, `std.strings`, error results | 45 |
| [cli_utility](#cli_utility) | a small `grep` | argument parsing, standard input, `List[String]`, exit status | 134 |
| [allocator](#allocator) | an arena allocator | `std.memory`, raw pointers inside `unsafe`, `init`/`deinit`, returned views | 78 |
| [generic_collection](#generic_collection) | a fixed-capacity ring buffer | generics with constant parameters, interfaces, `impl[N: usize]`, `List`, `Map` | 80 |
| [regions](#regions) | numeric kernels with tactics | `region`, `by [reduce, simd]`, `parallel`, `unroll`, `cold` | 71 |
| [multithreaded](#multithreaded) | counting primes on four threads | `spawn`, `task`, `await` | 39 |
| [c_interop](#c_interop) | calling C and being called from C | `extern`, `export`, function pointers, `unsafe` | 42 |
| [freestanding](#freestanding) | code without an operating system | `target = "freestanding"`, `export`, `raw_span` | 36 |

Run any of them from its directory:

```sh
cd examples/calculator
vanta run
```

The outputs below are the contents of each `expected_output.txt`; all ten
matched the real output when this page was written.

## hello

Prints one line. The template for every new project looks the same.

```text
Hello, Vanta!
```

## calculator

Parses and evaluates arithmetic expressions such as `2 * (3 + 4) * 5 - 1`.
The parser is a structure holding the input as a `str` and a position; it is
a view type, so it cannot outlive the text it reads. Every parsing function
returns `f64 ! CalcError`, and errors propagate with `try`. The error enum has
payload variants (`UnexpectedChar(char)`), and `main` turns errors into
messages with `match`.

```text
1 + 2 * 3 = 7
(1 + 2) * 3 = 9
-(4 - 10) / 2 = 3
2 * (3 + 4) * 5 - 1 = 69
7 / (3 - 3) = error: division by zero
12 + x = error: unexpected character x
(1 + 2 = error: the expression ends too early
```

## file_reader

Reads the file named by the first argument (default `assets/sample.txt`) with
`fs.read_file`, which returns `String ! fs.IOError`, and counts lines, words
and bytes with `std.strings`. It then tries to read `assets/missing.txt` and
matches on the `fs.IOError` value (`NotFound`) to show that a missing file is
an ordinary error, not a crash.

```text
file:  assets/sample.txt
lines: 3
words: 13
bytes: 70

assets/missing.txt: not found
```

## cli_utility

`find PATTERN [FILE...]` prints the lines that contain `PATTERN`, reading
standard input when no file is given. Options: `-i` (ignore case), `-n` (line
numbers), `-c` (count only), `-h` (help). Like `grep`, the exit status is 0 if
a line matched, 1 if none did and 2 on errors. Options are collected in a
structure with defaults; argument errors are an enum returned through
`-> Options ! ArgError`.

The test suite runs it with the arguments in `args.txt` (`-n -i vanta`) and
`stdin.txt` as input:

```sh
vanta run -- -n -i vanta < stdin.txt
```

```text
1:Vanta compiles to native code.
3:Regions in VANTA name a computation.
```

## allocator

An `Arena` type owns one block from `memory.alloc` and frees it in `deinit`.
`take[T](n)` hands out aligned, zeroed pieces as `span[T]?`. All raw-pointer
code is inside `unsafe` blocks in the type; its public methods are safe to
call. Because `take` returns a view of `self`, the compiler rejects calling
`reset()` while a span from `take` is still in use (V0309).

```text
81
-0.5
104
2
arena full
0
arena released
```

## generic_collection

`Ring[T: Copy, N: usize]` keeps the last `N` values in an inline array, with
`N` a compile-time constant. The `Summary` interface has a default method,
and `impl[N: usize] Summary for Ring[i64, N]` implements it for every
capacity. `report[S: Summary]` is a generic function using static dispatch.
The second half counts words with `List[String]` and `Map[String, i32]` from
`std.collections`.

```text
30 40 50 60 
a ring of the most recent values: total 180
3
3
0
```

## regions

Four functions that use regions and tactics:

| Function | Tactics | Computes |
|---|---|---|
| `dot` | `by [reduce, simd]` | the dot product of two spans |
| `square_all` | `by [unroll(4)]` with `each ref` | squares elements in place |
| `count_multiples` | `by [parallel, reduce]` | counts multiples of 7 below 10,000,000 on several threads |
| `check` | `by cold` | a rarely called function |

```text
999000.0
64
1428572
true
```

## multithreaded

Splits the range below 1,000,000 into four parts, starts one task per part
with `task t = spawn count_primes(lo, hi)`, and adds the results with
`await`, then checks the total against a single-threaded count. Each task
gets its arguments by value, so no data is shared.

```text
78498
true
```

## c_interop

Declares C library functions with `extern "strlen"`, `extern "abs"` and
`extern "qsort"`, calls them inside `unsafe`, and exports a Vanta comparison
function with `export "vanta_compare"` that `qsort` calls back through a
function pointer.

```text
5
42
-3 0 7 7 19 42 
```

## freestanding

A Fletcher-16 checksum and a population count compiled with
`target = "freestanding"` in `vanta.toml`: no C library and no runtime. The build produces an object file. The functions are exported
under C names and take a pointer and a length, which the Vanta code turns
into a span with `raw_span` inside `unsafe`. `host/host.c` is a C program
that links the object and calls the functions:

```sh
cd examples/freestanding
vanta build
cc host/host.c build/x86_64-freestanding/debug/freestanding.o -o host-demo
./host-demo
```

```text
51440
16
```
