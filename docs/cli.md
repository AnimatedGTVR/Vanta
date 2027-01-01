# The `vanta` command

Build and run already resolve dependencies listed in `vanta.toml`, cache
packages, and write exact versions to `vanta.lock`; `--offline` and `--locked`
control resolution. The source-level `use` declaration and confirmation before
installing a missing package on `vanta run` are part of the
[v0.30 work in progress](v0.30.md).

`vanta` is the compiler, build tool, test runner, formatter, documentation
generator, language server and package manager in one program. This page
lists every command, option, configuration key and environment variable in
Vanta 0.1.

All output below is real output from Vanta 0.2.0 on x86_64 Linux, captured
with `--color=never` in a project created by `vanta new hello`. Times and
sizes vary.

## The backend

Vanta 0.2 has no machine-code generator of its own. `vanta build` checks the
program, writes one C11 file (using GNU extensions), and compiles and links
it with a C compiler:

| Host | Supported C compilers |
|---|---|
| Linux | gcc or clang (`cc`, `gcc`, `clang` are tried in that order) |
| Windows | MinGW-w64 gcc or clang (`gcc`, `clang` are tried). MSVC `cl.exe` is not supported. |
| Cross to Windows from Linux | `x86_64-w64-mingw32-gcc` is used for `--target x86_64-windows` |

Choose another compiler with `--cc PATH`, `VANTA_CC`, `[build] cc` in
`vanta.toml`, or `[build] cc` in the user configuration. If the C compiler
rejects the generated code, `vanta` reports V0901; that is always a bug in
Vanta.

## Overview

```text
$ vanta help
vanta 0.2.0
The Vanta compiler, package manager and tools.

Usage:
  vanta <command> [options]

Build commands:
  build      Compile the current project or a .va file
  run        Build and run the program
  check      Check the program for errors without generating code
  test       Build and run the tests
  fmt        Format Vanta source files
  doc        Generate HTML documentation
  lsp        Start the language server (stdio)
  tui        Open the interactive project view
  version    Print the version
  help       Show help for a command

Package commands:
  new        Create a new project in a new directory
  init       Create a project in the current directory
  add        Add dependencies to vanta.toml
  remove     Remove dependencies from vanta.toml
  install    Resolve, fetch and verify dependencies; write vanta.lock
  update     Update locked dependencies to the newest compatible versions
  lock       Resolve dependencies and write vanta.lock
  list       Show the dependency tree
  search     Search the bundled source library and configured registries
  vendor     Copy dependencies into vendor/ for offline builds
  clean      Remove build output (and with --cache, the package cache)

Global options:
  -q, --quiet        Print only errors
  -v, --verbose      Print every step
      --color=WHEN   auto, always or never (NO_COLOR is honored)
      --plain        No color, no Unicode, no animation
      --json         Machine-readable output, one JSON object per line

Run `vanta help <command>` for the options of a command.
```

`vanta help <command>` shows a command's options. For package commands
`vanta <command> --help` works too; for build commands it does not in 0.2
(`vanta run --help` reports `unknown option`), so use `vanta help run`.

An unknown command gets a suggestion:

```text
$ vanta buidl
error: unknown command `buidl`
  = help: did you mean `vanta build`?
```

## Global options

| Option | Effect |
|---|---|
| `-q`, `--quiet` | print only errors (the program's own output is not affected) |
| `-v`, `--verbose` | print extra steps, such as checking statistics |
| `--color=auto` | color when standard error is a terminal, `NO_COLOR` is unset or empty, `TERM` is not `dumb`, and neither `--plain` nor `--json` is given (default) |
| `--color=always`, `--color` | always color |
| `--color=never` | never color |
| `--plain` | no color, no Unicode symbols, no animation |
| `--json` | one JSON object per line on standard output instead of human output |

An invalid value is a usage error:

```text
$ vanta --color=sometimes version
error: invalid value `sometimes` for `--color` (expected auto, always or never)
```

Human-readable status lines go to standard error, with the verb
right-aligned in 12 columns. Build commands (`build`, `run`, `check`, `test`)
start with a ` VANTA  v0.2.0` header line. Program output, `--json` events and
`vanta version` go to standard output.

## Build commands

### `vanta build`

```text
vanta build [options] [file.va | project dir]
```

Builds the project in the current directory (found by searching upward for
`vanta.toml`), a given project directory, or a single `.va` file.

| Option | Effect |
|---|---|
| `--release` | use the `release` profile |
| `--profile NAME` | use a profile from `vanta.toml` |
| `--target TARGET` | `native` (default), `x86_64-linux`, `x86_64-windows`, `aarch64-linux`, `freestanding` |
| `--lib` | build a static library (`lib<name>.a`, or `<name>.lib` on Windows) |
| `--shared` | build a shared library (`lib<name>.so` or `<name>.dll`) |
| `--emit-c` | copy the generated C file next to the output |
| `--cc PATH` | the C compiler to use |
| `--offline` | do not access the network while resolving dependencies |
| `--locked` | fail if `vanta.lock` would change |

```text
$ vanta build --release --emit-c
 VANTA  v0.2.0

   Compiling  hello v0.1.0
   Resolving  dependencies
    Finished  release [x86_64-linux] in 0.21s
              build/x86_64-linux/release/hello (14.2 KiB)
```

With `--json`:

```text
$ vanta --json build
{"event":"finished","artifact":"/home/user/hello/build/x86_64-linux/debug/hello","profile":"debug","target":"x86_64-linux"}
```

Libraries also produce a C header `<name>.h` that declares every `export`
function and `vt_library_init`.

### `vanta run`

```text
vanta run [build options] [file.va] [-- program arguments]
```

Builds like `vanta build`, then runs the program. Arguments after `--` go to
the program. The exit status of `vanta run` is the program's exit status (101
after a panic). If the program is killed by a signal, `vanta run` reports it
and exits with 128 plus the signal number:

```text
error: `build/x86_64-linux/debug/seg` was killed by signal 11 (SIGSEGV: invalid memory access, often a stack overflow from deep recursion)
```

```text
$ vanta run
 VANTA  v0.2.0

   Compiling  hello v0.1.0
   Resolving  dependencies
    Finished  debug [x86_64-linux] in 0.13s
              build/x86_64-linux/debug/hello (85.3 KiB)
     Running  build/x86_64-linux/debug/hello
6.0
4.0
2.25
```

### `vanta check`

```text
vanta check [file.va]
```

Runs the parser, type checker and ownership checker without generating C.

```text
$ vanta check
 VANTA  v0.2.0

    Checking  .
   Resolving  dependencies
    Finished  checked 4 modules, 53 functions in 0.01s
```

The counts include the standard library modules used by the program.

A program with errors:

```text
$ vanta check
 VANTA  v0.2.0

    Checking  .
   Resolving  dependencies
error[V0204]: incompatible types
 --> src/main.va:3:14
  |
3 |     x: i32 = "text"
  |              ^^^^^^ expected i32, found str
  |
  = help: use an integer value or change the declared type

warning[V0001]: unused variable `x`
 --> src/main.va:3:5
  |
3 |     x: i32 = "text"
  |     ^ never read
  |
  = help: remove it, or name it `_x` if that is intentional

error: could not compile `hello` (1 error, 1 warning)
```

The same with `--json`:

```text
{"event":"diagnostic","severity":"error","code":"V0204","message":"incompatible types","file":"src/main.va","line":3,"column":14,"end_line":3,"end_column":20,"label":"expected i32, found str","help":["use an integer value or change the declared type"],"notes":[]}
{"event":"diagnostic","severity":"warning","code":"V0001","message":"unused variable `x`","file":"src/main.va","line":3,"column":5,"end_line":3,"end_column":6,"label":"never read","help":["remove it, or name it `_x` if that is intentional"],"notes":[]}
```

Every code is explained in [diagnostics.md](diagnostics.md).

### `vanta test`

```text
vanta test [filter] [--release]
```

Compiles all `test "name" [ ... ]` blocks in `src/` and `tests/*.va` into a
test binary (`<name>-test`) and runs every test in its own process. With a
filter, only tests whose names contain the filter run. Exit status: 0 if all
tests pass, 1 otherwise.

```text
$ vanta test
 VANTA  v0.2.0

   Compiling  hello v0.1.0
   Resolving  dependencies
    Finished  debug [x86_64-linux] in 0.07s
              build/x86_64-linux/debug/hello-test (77.4 KiB)
     Running  4 tests
   PASS   rect area 0.4ms
   PASS   arithmetic works 0.2ms
   PASS   square is square 0.4ms
   FAIL   this one fails 0.2ms
              panic: assertion failed: 2 * 2 == 5 (math is broken)
                at /home/user/hello/tests/main_test.va:15

  Result  3 passed, 1 failed in 1.4ms
```

```text
$ vanta --json test arith
{"event":"finished","artifact":"/home/user/hello/build/x86_64-linux/debug/hello-test","profile":"debug","target":"x86_64-linux"}
{"event":"test","name":"arithmetic works","result":"pass"}
{"event":"summary","passed":1,"failed":0}
```

A failing test's event has `"result":"fail"` and an `"output"` field with
the test's output and panic message.

The test binary can also be run directly: `<name>-test --list` prints the test
names, `<name>-test --run N` runs test number `N`.

### `vanta fmt`

```text
vanta fmt [--check] [files or directories]
```

Formats `.va` files in place. Without paths it formats `src/`, `tests/` and
`examples/` of the project. The formatter uses 4-space indentation, keeps your
line breaks and blank lines (at most one blank line in a row), normalizes
spacing around operators, and never changes bracket adjacency, which is
significant. It checks that the token sequence is unchanged before writing.

```text
$ vanta fmt --check src/messy.va
src/messy.va
 Unformatted  1 of 1 file would change; run `vanta fmt`
$ vanta fmt src/messy.va
   Formatted  1 of 1 file
```

With `--check`, nothing is written and the exit status is 1 if any file
would change.

### `vanta doc`

```text
vanta doc [--out DIR] [--std]
```

Writes HTML documentation from `///` comments for the project's modules into
`build/doc` (or `DIR`). `--std` documents the standard library instead
(into `build/doc/std`). The pages are static HTML and CSS without scripts.

```text
$ vanta doc
  Documented  2 modules in build/doc/index.html
```

### `vanta lsp`

Runs a Language Server Protocol server over standard input and output. It
supports:

| Feature | Notes |
|---|---|
| diagnostics | on open, change and save |
| document symbols | |
| formatting | the same formatter as `vanta fmt` |
| go to definition | top-level items in the file, and names from imported modules (`io.print` opens `stdlib/io.va`) |
| hover | the signature and `///` documentation of functions, types, fields and methods; a short explanation of keywords and built-in types |
| completion | names in scope, keywords and types; module members after `io.`; fields, methods and variants after `List.`, `self.` or a variable; module names after `use std.` |

Hover and completion read source code, not the type checker, so they work
while a file has errors. The type of a variable for `x.` completion is taken
from its declaration (`x = Name(...)`, `x: Name`); when it cannot be
determined, no members are offered. Rename is not implemented.

### `vanta tui`

An interactive terminal view of the project for building, testing and
reading diagnostics. It needs an interactive terminal and refuses to start
when `CI` is set or output is not a terminal. It is included when `vanta` is
built with the default `tui` feature.

### `vanta version`

```text
$ vanta version
vanta 0.2.0 (x86_64-linux)
$ vanta --json version
{"name":"vanta","version":"0.2.0","host":"x86_64-linux"}
```

## Package commands

Vanta has no public online registry. Packages come from local paths, git
repositories, the source library bundled with the toolchain (`srclib`, in
`<VANTA_ROOT>/packages/`), and registries configured in `config.toml`. The
0.2 toolchain's `srclib` contains `geometry`, `argparse` and `jsonwrite`
(version 0.1.0 each), so `vanta add argparse` works offline.

| Command | Purpose | Options |
|---|---|---|
| `vanta new <path>` | create a project in a new directory, run `git init` | `--lib`, `--name <name>` |
| `vanta init` | create a project in the current directory (keeps existing files; fails if `vanta.toml` exists) | `--lib`, `--name <name>` |
| `vanta add <name>[@req]...` | add dependencies, then resolve and lock | `--path <dir>`, `--git <url>`, `--tag`, `--branch`, `--rev`, `--registry <name>`, `--dev`, `--target <os>`, `--offline` |
| `vanta remove <name>...` | remove dependencies | `--dev`, `--target <os>`, `--offline` |
| `vanta install` | resolve, fetch, verify SHA-256 checksums, write `vanta.lock` | `--offline`, `--locked` |
| `vanta update [<name>...]` | update to the newest allowed versions | `--offline` |
| `vanta lock` | resolve and write `vanta.lock` | `--offline` |
| `vanta list` | show the dependency tree | `--target <os>`, `--offline`, `--locked` |
| `vanta search <query>` | search srclib and configured registries | `--registry <name>`, `--offline` |
| `vanta vendor` | copy dependencies into `vendor/<name>-<version>/` | `--offline` |
| `vanta clean` | remove `build/` | `--cache` also removes the package cache |

```text
$ vanta new hello
 VANTA  v0.2.0  New project

     Created  application `hello` in hello/
              vanta.toml, vanta.lock, README.md, src/main.va, tests/main_test.va, examples/.gitkeep, assets/.gitkeep, .gitignore

              next: cd hello && vanta run
```

```text
$ vanta clean
 VANTA  v0.2.0  Clean

    Removing  build (257 KiB)

    Finished  257 KiB freed
$ vanta --json clean
{"event":"removed","kind":"build","path":"/home/user/hello/build","bytes":505778}
{"event":"finished","command":"clean","bytes":505778}
```

When `vendor/` contains the locked version of a package, it is used instead
of the network (the checksum is still verified).

## `vanta.toml`

```toml
[package]
name = "hello"              # required: lowercase letters, digits, `_`, `-`; starts with a letter; at most 64 characters
version = "0.1.0"           # required: semantic version
description = "A Vanta application"
license = "MIT"
authors = ["Ada <ada@example.com>"]
repository = "https://example.com/hello.git"
kind = "bin"                # "bin" or "lib"; default: "lib" if src/lib.va exists and src/main.va does not

[build]
entry = "src/main.va"       # default: src/main.va, or src/lib.va for libraries
output = "build"            # output directory
target = "native"           # default target
cc = "clang"                # C compiler

[dependencies]
vector = "^0.2"                                  # from srclib
geometry = { path = "../geometry" }
net = { git = "https://example.com/net.git", tag = "v1.0.0" }   # or branch = / rev =
fast = { version = "1.2", registry = "company" }

[dev-dependencies]          # only for `vanta test`

[profile.bench]
inherits = "release"        # "debug" or "release"
optimization = 3            # 0, 1, 2, 3, "s" or "z"
debug = true                # debug information (-g)
contracts = true            # check require/ensure
lto = true                  # link-time optimization (-flto)
strip = false               # strip symbols (-s)

[target.linux]
link = ["m", "ssl"]         # extra libraries passed as -l<name>

[target.windows.dependencies]
winapi = { path = "../winapi" }
```

Target OS names: `linux`, `windows`, `macos`, `freestanding`. Unknown keys
are errors, with a suggestion when a known key is close.

### Profiles

| Key | `debug` | `release` |
|---|---|---|
| `optimization` | 0 (`-O0`) | 3 (`-O3`) |
| `debug` | true (`-g`) | false |
| `contracts` | true | false |
| `lto` | false | true (`-flto`) |
| `strip` | false | true (`-s`) |

`optimization = "z"` is passed as `-Oz`, which needs GCC 12 or newer, or
Clang. Integer overflow and bounds checks are on in every profile; the
wrapping operators `+%`, `-%` and `*%` skip the overflow check where they are
written.

## User configuration: `config.toml`

`<VANTA_HOME>/config.toml` (default `~/.vanta/config.toml`):

```toml
[build]
jobs = 8                     # validated; not used by 0.2 builds
cc = "gcc"

[registries.company]
index = "https://git.example.com/vanta-index.git"

[net]
offline = false

[cache]
dir = "/var/cache/vanta"     # default: <VANTA_HOME>/cache
```

Precedence, highest first: command-line flag, environment variable,
project `vanta.toml` (only `cc`), `config.toml`, built-in default.

## Environment variables

| Variable | Effect |
|---|---|
| `VANTA_ROOT` | toolchain root containing `stdlib/`, `runtime/`, `packages/` and `templates/`; default: found next to the `vanta` executable, or the source checkout it was built from |
| `VANTA_HOME` | user directory for `config.toml` and the package cache; default `~/.vanta` |
| `VANTA_CC` | C compiler (same as `--cc`) |
| `VANTA_JOBS` | parallel jobs; validated but not used by 0.2 builds |
| `VANTA_OFFLINE` | `1`, `true`, `yes` or `on`: package commands use no network (`vanta build` uses only `--offline`) |
| `VANTA_THREADS` | at run time: the maximum number of worker threads for `parallel` regions |
| `NO_COLOR` | non-empty: disables color |
| `CI` | set: disables interactive features; `vanta tui` refuses to start |
| `TERM=dumb` | disables color |
| `COLUMNS` | terminal width for wrapping |

An invalid value in any of these settings (for example `VANTA_JOBS=abc`)
stops the build with an error that names the setting.

## Exit status

| Status | Meaning |
|---|---|
| 0 | success |
| 1 | compile error, build failure, failed test, package error, `fmt --check` found changes |
| 2 | usage error: unknown command or option, invalid option value |
| 101 | a Vanta program panicked (from `vanta run` or running the binary) |
| 128 + N | `vanta run` or `vanta test`: the program was killed by signal N |
| other | `vanta run` returns the program's own exit status |

## Output layout

```text
build/
  <target>/            x86_64-linux, x86_64-windows, aarch64-linux, x86_64-freestanding
    <profile>/         debug, release or a custom profile
      hello            the program (hello.exe on Windows)
      hello-test       the test binary
      libhello.a       with --lib (and hello.h)
      hello.c          with --emit-c
      obj/             generated C, object files, cache stamps
  doc/                 vanta doc output
```

A single file `dir/prog.va` builds into `dir/build/<target>/<profile>/prog`.

Builds are cached: the cache key is a SHA-256 hash of the C compiler and its
version, the flags, the linked libraries, the runtime sources and the
generated C. An unchanged build prints `(up to date)` instead of a time. The
runtime is compiled once per configuration and cached as
`obj/vanta_rt-<hash>.o`.

## Targets

| Target | Output | Notes |
|---|---|---|
| `native` | for the host | default |
| `x86_64-linux` | ELF executable | |
| `x86_64-windows` | PE executable (`.exe`) | on Linux needs `x86_64-w64-mingw32-gcc` |
| `aarch64-linux` | ELF executable | **Untested in 0.2.** On other hosts, uses `aarch64-linux-gnu-gcc` (or `VANTA_CC`/`--cc`), and fails with an error if no cross compiler is found. |
| `freestanding` | object file (`.o`) | no runtime, no allocator, no threads; compiled with `-ffreestanding -fno-builtin -fno-stack-protector`; panics trap. Link it into your own program (see the `freestanding` example). |

## C compiler flags

For reference, the generated C is compiled with:

| Setting | Flags |
|---|---|
| always | `-std=gnu11 -fno-strict-aliasing -fopenmp-simd -w` |
| optimization | `-O0`...`-O3`, `-Os` |
| `debug = true` | `-g` |
| `lto = true` | `-flto` |
| `strip = true` | `-s` |
| `--shared` | `-fPIC -shared` |
| freestanding | `-ffreestanding -DVT_FREESTANDING=1 -fno-builtin -fno-stack-protector` |
| hosted link | `-lm -pthread` and the `link` libraries |

## Using Vanta in CI

```sh
vanta fmt --check
vanta --json check
vanta test
vanta build --release --locked
```

Set `NO_COLOR=1` or pass `--color=never` for plain logs. `--json` output is
stable line-delimited JSON:

| Event | Fields |
|---|---|
| `diagnostic` | `severity`, `code`, `message`, `file`, `line`, `column`, `end_line`, `end_column`, `label`, `help` (list), `notes` (list) |
| `finished` (build) | `artifact`, `profile`, `target` |
| `test` | `name`, `result` (`pass` or `fail`), `output` (on failure) |
| `summary` | `passed`, `failed` |
| `error` | `message` |
| `removed` (clean) | `kind`, `path`, `bytes` |
| `finished` (clean) | `command`, `bytes` |
