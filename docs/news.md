# News

## 2027-01-01: Vanta 0.30 work begins

The compiler now accepts `int`, `float`, and `string` as simple type names,
and `using` as an import spelling. Read the [v0.30 work page](v0.30.md) for what
works today and what remains planned. The [Modularity page](coming-from-modularity.md)
now covers the intended Add-on and ModuPak use.

## 2026-12-30: Vanta Add-ons and ModuPaks are planned for Modularity

[Modularity](https://www.moduengine.xyz/), the game engine, plans to use Vanta
for Add-ons and ModuPaks. The integration is in progress; the engine API and
packaging steps are not released yet. [Read more](coming-from-modularity.md).

## 2026-12-30: A playground, editor support, and compile-time functions

- **[The playground](playground.md)**: write and run Vanta in your browser.
  The real compiler checks your code as you type, and a C compiler built to
  WebAssembly ([wcc](https://github.com/tyfkda/xcc)) turns the result into a
  program that runs right in the page.
- **VS Code**: the extension now shows errors, hover documentation and
  completion, and jumps to definitions, also into the standard library. Get
  `vanta-vscode-<version>.vsix` from the next release, or build it from
  `editors/vscode`. Other editors get the same through `vanta lsp`.
- **Constants can call functions**: `const TABLE = build_table()` runs the
  function while compiling.
- **`match` can move values out**: `match load() [ ok(file): keep(file) ... ]`
  no longer needs `unwrap`.

- **A bigger standard library**: JSON (`std.json`), random numbers
  (`std.random`), dates and times (`time.DateTime`), listing folders and
  reading file information (`fs.list_dir`, `fs.metadata`), and running a
  program to read what it prints (`process.output`). All of it works in the
  playground too.

These are on `main` now and will be in the next release.

## 2026-12-30: Vanta 0.2: immutable by default, and a website

Vanta 0.2.0 is out. The big change: **variables no longer change unless you
say so.**

```vanta
use std.io

func main() -> i32 [
    limit = 3          // cannot change
    mut count = 0      // can change
    while (count < limit) [
        count += 1
    ]
    io.print(count)
    return 0
]
```

Forget a `mut` and the compiler points at the declaration and tells you
where to add it. In the same spirit, a variable can no longer quietly reuse
the name of one from an outer block.

Two new ways to write everyday code:

- **`ask ... else`** handles an error right where it happens:
  `port = ask parse(text) else [ yield 8080 ]`.
- **Rule functions** list results from top to bottom:

```vanta
func shipping(weight_kg: i32) -> i32
    when weight_kg > 20: 30
    when weight_kg > 5: 12
    else: 5
```

And Vanta has a home on the web: this site, with [a tour of the
language](tour.md), a page for people [coming from other
languages](coming-from.md) (C#, Lua, C, C++, Rust, Go, Zig, Odin and more),
and the full [standard library reference](std/index.html).

Read the [release notes](release-notes/v0.2.0.md) for the details and how
to upgrade from 0.1, or [download 0.2.0](https://github.com/AnimatedGTVR/Vanta/releases/tag/v0.2.0).

## 2026-12-24: Vanta 0.1, the first release

The first official release of the remade language: ownership-checked memory
without a garbage collector, errors as values, a standard library of 19
modules, a package manager, formatter, test runner and language server, for
Linux and Windows. [Release notes](release-notes/v0.1.0.md).
