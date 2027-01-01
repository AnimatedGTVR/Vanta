![Vanta](Assets/Vanta.png)

# Vanta

Vanta is a compiled systems programming language with ownership-based memory
management, no garbage collector and no required runtime. Programs compile
ahead of time to native executables and libraries for Linux and Windows.

**[Website and documentation](https://xenotechworks.github.io/Vanta/)** ·
[A tour of Vanta](https://xenotechworks.github.io/Vanta/tour.html) ·
[Playground](https://xenotechworks.github.io/Vanta/playground/) ·
[Install](https://xenotechworks.github.io/Vanta/install.html)

```vanta
use std.io
use std.collections [List]

type Position [
    x: f64 = 0.0
    y: f64 = 0.0
]

type Health [
    hp: i32 = 100
]

/// Composition: a Player has the fields and methods of Position and Health.
type Player with Position, Health [
    name: String
]

enum ParseError [ Empty, NotANumber ]

func parse_hp(text: str) -> i32 ! ParseError [
    when (text.len() == 0) [ fail ParseError.Empty ]
    mut n = 0
    each c in text [
        when (c < '0' || c > '9') [ fail ParseError.NotANumber ]
        n = n * 10 + (c as i32 - '0' as i32)
    ]
    return n
]

/// A region states what it computes and how it may run.
func total_hp(players: span[Player]) -> i64 [
    region sum [
        mut acc: i64 = 0
        each ref p in players [ acc += p.hp as i64 ]
        yield acc
    ] -> total by [reduce]
    return total
]

func main() -> i32 ! ParseError [
    mut team = List[Player]()
    team.push(Player(name: String.from("Ada"), Health: Health(hp: try parse_hp("120"))))
    team.push(Player(name: String.from("Lin"), Health: Health(hp: try parse_hp("95"))))
    io.print(total_hp(team.as_span()))      // 215
    return 0
]
```

Square brackets are blocks, arrays, indexing and generics; parentheses are
calls, parameters and grouping. There are no braces, no required semicolons,
and indentation has no meaning.

## Status

**Vanta 0.30 work is underway on `main`.** The compiler accepts `int`, `float`,
`string`, and `using` imports. The project dependency meaning of `use`, folder
imports, and the run installation prompt are being designed; see the
[v0.30 work page](docs/v0.30.md). The book now has a
[Coming from Modularity?](docs/coming-from-modularity.md) guide for the planned
Add-on and ModuPak integration.


**Version 0.2.0** is the current release: locals are immutable unless
declared `mut`, and the language gained `ask ... else` and ordered rule
functions (see the [changelog](CHANGELOG.md)). The compiler, standard library,
package manager, formatter, test runner, documentation generator and
language server work and are tested on Linux x86-64 and Windows x86-64.
The language and library will still change before 1.0. Read
[docs/limitations.md](docs/limitations.md) before using Vanta for anything
important.

Vanta compiles to C and uses GCC or Clang to produce machine code; you need
one of them installed. See [docs/architecture.md](docs/architecture.md).

## What the compiler checks

- **Ownership.** Values that own memory or other resources have exactly one
  owner and are freed when it goes out of scope. Use after move, double
  free, dangling views and iterator invalidation are compile errors.
- **Borrowing.** Parameters are read-only borrows unless marked `mut` or
  `own`; a `mut` argument cannot alias another argument.
- **No null.** Absence is an optional type (`T?`), and errors are values
  (`-> T ! E`, `try`, `fail`).
- **Run-time checks** for array bounds, integer overflow and lossy casts, in
  every build profile.
- **Contracts.** `require` and `ensure` clauses, compile-time asserts.
- **Tactics are checked.** `by [parallel, reduce]` on a region is accepted
  only if the code is a valid parallel reduction; a tactic that cannot be
  applied produces a diagnostic.

Code in `unsafe` blocks (raw pointers, manual allocation, C calls) is not
checked. [docs/safety.md](docs/safety.md) compares what Vanta catches with
C, C++, Rust and Go on the same programs.

## Install

Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/XenoTechWorks/Vanta/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/XenoTechWorks/Vanta/main/scripts/install.ps1 | iex
```

Both scripts verify the release checksum before installing. Archives,
checksums and manual steps: [docs/install.md](docs/install.md).

## First project

```sh
vanta new hello
cd hello
vanta run
```

```text
 VANTA  v0.2.0

   Compiling  hello v0.1.0
   Resolving  dependencies
    Finished  debug [x86_64-linux] in 0.07s
              build/x86_64-linux/debug/hello (84.0 KiB)
     Running  build/x86_64-linux/debug/hello
Hello from hello!
```

Then `vanta test`, `vanta build --release`, `vanta fmt` and `vanta doc`. The
[getting started guide](docs/getting-started.md) continues from here.

## Tools

One `vanta` binary contains:

| | |
|---|---|
| compiler | `build`, `run`, `check`; executables, static and shared libraries (`.a`/`.so`, `.lib`/`.dll`), freestanding objects |
| package manager | `new`, `init`, `add`, `remove`, `install`, `update`, `lock`, `list`, `search`, `vendor`, `clean`; `vanta.toml` and `vanta.lock` with checksums |
| test runner | `test`, with `test "name" [ ... ]` blocks in sources and `tests/` |
| formatter | `fmt`, `fmt --check` |
| documentation | `doc` builds HTML from `///` comments |
| editor support | `lsp` language server (errors, hover, completion, go to definition, formatting); a VS Code extension and Vim syntax in [editors/](editors) |
| `tui` | an optional terminal view of a project |

Dependencies come from local paths, git repositories, private registries and
`srclib`, the source library bundled with the toolchain. There is no public
online registry yet.

## Documentation

**Website: <https://xenotechworks.github.io/Vanta/>**: the documentation as a
book, with [a tour of the language](docs/tour.md) for beginners. It is built
from `docs/` with [mdBook](https://rust-lang.github.io/mdBook/); run
`mdbook serve --open` here to preview changes.

| | |
|---|---|
| [Getting started](docs/getting-started.md) | a first program, project layout, tests |
| [Syntax](docs/syntax.md) | every construct with an example |
| [Types](docs/types.md) | numbers, strings, arrays, structs, enums, generics, interfaces |
| [Memory](docs/memory.md) | ownership, borrowing, `claim`, regions, `unsafe` |
| [Specification](docs/spec.md) | the language reference |
| [Standard library](docs/stdlib.md) | modules and their status |
| [CLI](docs/cli.md) | commands, flags, `vanta.toml`, environment variables |
| [Diagnostics](docs/diagnostics.md) | every error code |
| [Architecture](docs/architecture.md) | how the compiler works |
| [Examples](docs/examples.md) | ten complete programs in [examples/](examples) |
| [Benchmarks](docs/benchmarks.md) | methodology and measured results |
| [Safety](docs/safety.md) | what is checked, compared with other languages |
| [Limitations](docs/limitations.md) | known gaps in 0.2 |
| [Roadmap](docs/roadmap.md) | what comes next |

## Building from source

```sh
cargo build --release      # Rust 1.85+ and a C compiler
cargo test
./target/release/vanta test tests/stdlib
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the layout of the repository and
how to add tests.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
