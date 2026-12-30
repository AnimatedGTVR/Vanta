# Standard library

The standard library is written in Vanta (`stdlib/*.va`), with small C
helpers in the runtime (`runtime/vanta_rt.c`) for operating-system calls. Every
module has a POSIX (Linux) and a Win32 implementation of its system calls.
The per-module status, platforms and known limitations are listed in
[`stdlib/STATUS.md`](https://github.com/AnimatedGTVR/Vanta/blob/main/stdlib/STATUS.md).

> **Every type and function is in the [API reference](std/index.html)**,
> generated from the `///` comments in the source (`vanta doc --std` builds
> the same pages locally). Click a module name below to jump to it.

```vanta
use std.io                       // io.print(...)
use std.collections [List, Map]  // import names directly
use std.fs as files              // or rename the module
```

`std.core` is the prelude: it is loaded into every module without `use`.

## Modules

| module | contents | status |
|---|---|---|
| [`std.core`](std/std.core.html) | `String`, `Formatter`, `Display`, `AsStr`, `AsSpan`, `Index`, `Iterator`, marker interfaces (`Copy`, `Eq`, `Ord`, `Numeric`, `Integer`, `Float`, `Send`), `concat`, `to_string` | stable for 0.2 |
| [`std.io`](std/std.io.html) | `print`, `write`, `eprint`, `read_line`, `read_all`, `Writer` (buffered output) | minimal |
| [`std.memory`](std/std.memory.html) | `alloc`, `free`, `copy` (unsafe), `replace`, `swap`, `copy_span`, `Buffer[T]` | stable for 0.2 |
| [`std.collections`](std/std.collections.html) | `List[T]`, `Map[K, V]`, `Set[T]`, `Hash`, `sort`, `contains` | stable for 0.2 |
| [`std.strings`](std/std.strings.html) | searching, trimming, `split`, `lines`, `join`, `before`/`after`, `strip_prefix`, `pad_start`, case conversion, `replace`, `parse_int`, `parse_int_radix`, `parse_float` | stable for 0.2 |
| [`std.math`](std/std.math.html) | `abs`, `min`, `max`, `clamp`, `sqrt`, `pow`, trigonometry, rounding, constants | stable for 0.2 |
| [`std.encoding`](std/std.encoding.html) | hex, base64, UTF-8 validation | stable for 0.2 |
| [`std.json`](std/std.json.html) | `parse`, `Value` (look up, build, change), `stringify`, `pretty`, `quote` | new |
| [`std.random`](std/std.random.html) | `Random` (seeded or from the OS), `int`, `float`, `shuffle`, `secure_bytes` | new |
| [`std.path`](std/std.path.html) | `join`, `file_name`, `extension`, `stem`, `parent`, `is_absolute` | stable for 0.2 |
| [`std.fs`](std/std.fs.html) | `File` (with `seek`), `read_file`, `write_file`, `append_file`, `list_dir`, `metadata`, `copy_file`, `exists`, `remove`, `rename`, `create_dir_all`, `remove_dir_all`, `IOError` | minimal |
| [`std.env`](std/std.env.html) | `args`, `arg`, `get`, `set`, `current_dir` | minimal |
| [`std.process`](std/std.process.html) | `run`, `output` (capture what a program prints), `output_with_input`, `exit`, `id` | minimal |
| [`std.time`](std/std.time.html) | `Instant`, `Duration`, `sleep`, `unix_seconds`, `DateTime` (UTC dates: `format`, `parse`, `weekday`, `add_days`) | stable for 0.2 |
| [`std.system`](std/std.system.html) | `os`, `arch`, `is_windows`, `line_ending`, `cpu_count` | stable for 0.2 |
| [`std.thread`](std/std.thread.html) | `sleep`, `yield_now`, `current_id`, `cpu_count` | minimal |
| [`std.sync`](std/std.sync.html) | `Mutex`, `AtomicI64`, `AtomicUsize`, `AtomicBool` | experimental |
| [`std.net`](std/std.net.html) | blocking IPv4 TCP: `TcpListener`, `TcpStream` | experimental |
| [`std.platform.linux`](std/std.platform.linux.html) | raw Linux calls (`getpid`, ...) | experimental |
| [`std.platform.windows`](std/std.platform.windows.html) | raw Windows calls (`GetCurrentProcessId`, ...) | experimental |

"Minimal" modules work and are tested but are deliberately small;
"experimental" ones may change; "new" ones are new on `main` and may still
change before the next release. Threads are created with the language's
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

Reading JSON, and a date:

```vanta
use std.io
use std.json
use std.time [DateTime]

func main() -> i32 ! json.ParseError [
    v = try json.parse("{\"name\": \"Ada\", \"born\": \"1815-12-10\"}")
    io.print(v.get_str("name") ?? "nobody")
    born = DateTime.parse(v.get_str("born") ?? "") ?? DateTime()
    io.print(born.format("%A, %B %d %Y"))
    return 0
]
```

The [examples](examples.md) use `fs`, `env`, `strings`, `collections`,
`memory` and `io`; `tests/stdlib/` has tests for every public function.
