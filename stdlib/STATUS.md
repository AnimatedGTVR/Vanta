# Standard library status (Vanta 0.2)

Status levels:

- **stable for 0.2**: API intended to stay; covered by tests on Linux, including
  AddressSanitizer + UndefinedBehaviorSanitizer runs.
- **minimal**: works and is tested, but deliberately small; expect additions.
- **experimental**: works in the tested cases; the API or the guarantees are
  likely to change.

"Windows" below means: the module and its runtime C code compile with
`x86_64-w64-mingw32-gcc` and the whole test suite cross-builds with
`vanta build --target x86_64-windows`, but **nothing has been run on Windows**
(no Windows machine or Wine was available). Treat Windows support as untested.

| Module | Status | Platforms | Known limitations |
|---|---|---|---|
| `std.core` | stable for 0.2 | all (freestanding: no `String`/`Formatter`) | Floats print with the shortest digits that round-trip: positional for exponents -5..16 (`2500.0`, `0.001`), scientific otherwise (`1e301`). |
| `std.io` | minimal | Linux (tested), Windows (untested) | `print`/`write` are unbuffered (no `flush` needed); `Writer` buffers, and writes when it is flushed or goes out of scope. `read_line` reads through C `stdin`; on Windows the console input code page is not switched to UTF-8, so non-ASCII console input may be mangled (invalid UTF-8 becomes U+FFFD). |
| `std.memory` | stable for 0.2 | all hosted | `alloc`/`free`/`copy` are `unsafe` and untracked. `Buffer[T]` requires `T: Copy`. A raw-pointer write `p[i] = v` does not drop the old value (by design; see the module doc). |
| `std.collections` | stable for 0.2 | all hosted | `Hash` carries its own `equals`, because the compiler's `Eq` marker does not cover `String`. Hashes (FNV-1a, splitmix64) are not DoS-resistant. Map lookups need an owned key (`m.get(String.from("k"))`); there is no borrowed-`str` lookup for `String` keys. `contains`/`index_of` on `List` need `T: Eq` (via the `Search` interface); `get_or` needs `V: Copy` (via `MapGetOr`). Removing from a `Map` moves the last entry into the hole, so `keys()` order is insertion order only until the first removal. `sort` is an unstable heapsort and cannot sort `span[str]` (views cannot be generic arguments there). |
| `std.strings` | stable for 0.2 | all hosted | Case conversion and trimming are ASCII-only. `parse_int` is decimal only (no `0x`, no `_`). `parse_float` uses C `strtod` (affected by `setlocale`, rejects input longer than 127 bytes). `split`/`lines` copy into `List[String]`; there is no lazy split iterator. |
| `std.math` | stable for 0.2 | Linux (tested), Windows (untested) | `f64` only; no `f32` variants. Generic `abs` of the most negative signed integer panics (overflow). |
| `std.encoding` | stable for 0.2 | all hosted | Base64 is the standard alphabet with padding only (no URL-safe alphabet, no whitespace skipping). |
| `std.json` | new | all hosted | Numbers are `f64` (integers exact up to 2^53). Objects are lists of members: looking up a key is a linear search. Nesting is limited to 512 levels. |
| `std.random` | new | Linux (tested), Windows (untested) | `Random` (xoshiro256**) is not for secrets; `secure_bytes` reads `/dev/urandom` (POSIX) or `RtlGenRandom` (Windows). |
| `std.path` | stable for 0.2 | all | Pure string functions. `/` and `\` are separators everywhere; drive prefixes (`C:`) are recognized; UNC paths (`\\server\share`) are not treated specially. `\foo` counts as absolute. |
| `std.fs` | minimal | Linux (tested), Windows (untested) | `list_dir` returns names sorted by bytes. `metadata` gives kind, size, modification time and a read-only flag; no other timestamps, no permission changes, no creating links. `exists` follows symlinks and returns `false` when a path cannot be checked. Closing errors are only reported by an explicit `close()`. |
| `std.env` | minimal | Linux (tested), Windows (untested) | On Windows, `args()` comes from the C runtime's ANSI `argv`, so non-ASCII arguments may be lost. `set`/`remove` are not thread-safe with respect to concurrent readers of the environment (C `setenv`). |
| `std.process` | minimal | Linux (tested), Windows (untested) | `run` inherits stdio and waits; `output` collects stdout and stderr in memory (and can feed stdin) and waits. No streaming pipes, no environment or working-directory overrides. Windows argument quoting follows the Microsoft C runtime rules. `exit` does not run destructors. |
| `std.time` | stable for 0.2 | Linux (tested), Windows (untested) | `DateTime` is UTC only: no time zones or daylight saving (`parse` converts offsets to UTC). `format` has English names only. Windows `sleep` rounds up to milliseconds. |
| `std.system` | stable for 0.2 | all hosted | `os()`/`arch()` are compile-time facts about the target. |
| `std.thread` | minimal | Linux (tested), Windows (untested) | Threads are started with the language's `spawn`/`await`; this module only has `sleep`, `yield_now`, `current_id` and `cpu_count`. |
| `std.sync` | experimental | Linux (tested, also under ThreadSanitizer), Windows (untested) | `Mutex` is a plain lock that does not own the protected data (no guard type, not reentrant). Sharing works by passing the value as a read-only argument to `spawn`; the compiler does not prove the value outlives the task or that there are no data races. |
| `std.net` | experimental | Linux (tested), Windows (untested) | Blocking IPv4 TCP only: no IPv6, UDP, timeouts or non-blocking mode. Host names resolve through `getaddrinfo`. On Windows `ws2_32.dll` is loaded at run time, so nothing extra has to be linked. |
| `std.platform.linux` | experimental | Linux only (empty elsewhere) | A few raw calls: `getpid`, `getppid`, `getuid`, `geteuid`. |
| `std.platform.windows` | experimental | Windows only (empty elsewhere; untested) | A few raw `kernel32` calls: `GetCurrentProcessId`, `GetCurrentThreadId`, `GetLastError`, `GetTickCount64`. |

## Tests

`vanta test tests/stdlib` runs the test project in `tests/stdlib/` (one
`tests/<module>_test.va` file per module). To run the same tests under the
sanitizers, build them once with `vanta test tests/stdlib`, then:

```sh
gcc -std=gnu11 -g -O1 -fsanitize=address,undefined -fno-sanitize-recover=undefined \
    -I runtime tests/stdlib/build/x86_64-linux/debug/obj/stdlib_tests-test.c \
    runtime/vanta_rt.c -lm -pthread -o /tmp/stdlib_asan && /tmp/stdlib_asan
```

Some tests are Linux-specific (they use `sh`, `true`, `/tmp`, `dup2` or
`std.platform.linux`).
