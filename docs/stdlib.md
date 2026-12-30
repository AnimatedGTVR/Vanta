# Standard library

The standard library is written in Vanta (`stdlib/*.va`), with small C
helpers in the runtime (`runtime/vanta_rt.c`) for operating-system calls. Every
module has a POSIX (Linux) and a Win32 implementation of its system calls.
The per-module status, platforms and known limitations are listed in
[`stdlib/STATUS.md`](https://github.com/AnimatedGTVR/Vanta/blob/main/stdlib/STATUS.md); `vanta doc --std` generates HTML
reference pages from the `///` comments.

```vanta
use std.io                       // io.print(...)
use std.collections [List, Map]  // import names directly
use std.fs as files              // or rename the module
```

`std.core` is the prelude: it is loaded into every module without `use`.

## Modules

| module | contents | status |
|---|---|---|
| `std.core` | `String`, `Formatter`, `Display`, `AsStr`, `AsSpan`, `Index`, `Iterator`, marker interfaces (`Copy`, `Eq`, `Ord`, `Numeric`, `Integer`, `Float`, `Send`), `concat`, `to_string` | stable for 0.2 |
| `std.io` | `print`, `write`, `eprint`, `read_line` | minimal |
| `std.memory` | `alloc`, `free`, `copy` (unsafe), `replace`, `swap`, `copy_span`, `Buffer[T]` | stable for 0.2 |
| `std.collections` | `List[T]`, `Map[K, V]`, `Set[T]`, `Hash`, `sort`, `contains` | stable for 0.2 |
| `std.strings` | searching, trimming, `split`, `lines`, `join`, case conversion, `replace`, `parse_int`, `parse_float` | stable for 0.2 |
| `std.math` | `abs`, `min`, `max`, `clamp`, `sqrt`, `pow`, trigonometry, rounding, constants | stable for 0.2 |
| `std.encoding` | hex, base64, UTF-8 validation | stable for 0.2 |
| `std.path` | `join`, `file_name`, `extension`, `stem`, `parent`, `is_absolute` | stable for 0.2 |
| `std.fs` | `File`, `read_file`, `write_file`, `append_file`, `exists`, `remove`, `rename`, `create_dir_all`, `IOError` | minimal |
| `std.env` | `args`, `arg`, `get`, `set`, `current_dir` | minimal |
| `std.process` | `run`, `exit`, `id` | minimal |
| `std.time` | `Instant`, `Duration`, `sleep`, `unix_seconds` | stable for 0.2 |
| `std.system` | `os`, `arch`, `is_windows`, `line_ending`, `cpu_count` | stable for 0.2 |
| `std.thread` | `sleep`, `yield_now`, `current_id`, `cpu_count` | minimal |
| `std.sync` | `Mutex`, `AtomicI64`, `AtomicUsize`, `AtomicBool` | experimental |
| `std.net` | blocking IPv4 TCP: `TcpListener`, `TcpStream` | experimental |
| `std.platform.linux` | raw Linux calls (`getpid`, ...) | experimental |
| `std.platform.windows` | raw Windows calls (`GetCurrentProcessId`, ...) | experimental |

"Minimal" modules work and are tested but are deliberately small;
"experimental" ones may change. Threads are created with the language's
`spawn` and `await`; see [memory.md](memory.md) for what the compiler does and
does not check about sharing data between tasks.

## Freestanding code

Programs built with `--target freestanding` have no operating system and no C
library. They can use the language itself, `std.core`'s interfaces and
functions that do not allocate, and `std.path`/`std.encoding` functions that
do not return `String`. `String`, `Formatter` and every module that performs
I/O or allocates need a hosted target. A failed runtime check executes a
trap instruction instead of printing a message. See
[`examples/freestanding`](https://github.com/AnimatedGTVR/Vanta/tree/main/examples/freestanding).

## Examples

```vanta
use std.io
use std.fs
use std.strings
use std.collections [Map]

func word_counts(path: str) -> Map[String, i32] ! fs.IOError [
    text = try fs.read_file(path)
    mut counts = Map[String, i32]()
    each ref word in strings.split_whitespace(text.as_str()).as_span() [
        n = counts.get_or(word.clone(), 0)
        counts.insert(word.clone(), n + 1)
    ]
    return counts
]
```

The [examples](examples.md) use `fs`, `env`, `strings`, `collections`,
`memory` and `io`; `tests/stdlib/` has tests for every public function.
