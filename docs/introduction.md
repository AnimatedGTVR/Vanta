# The Vanta Book

Vanta is a compiled systems programming language with ownership-based memory
management, no garbage collector and no required runtime. Programs compile
ahead of time to native executables and libraries for Linux and Windows.

```vanta
use std.io
use std.collections [List]

type Player [
    name: String
    hp: i32 = 100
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

func rank(hp: i32) -> str
    when hp >= 100: "healthy"
    when hp > 0: "hurt"
    else: "down"

func main() -> i32 [
    mut team = List[Player]()
    hp = ask parse_hp("95") else [ yield 0 ]
    team.push(Player(name: String.from("Lin"), hp: hp))
    each ref p in team.as_span() [
        io.print(rank(p.hp))
    ]
    return 0
]
```

Square brackets are blocks, arrays, indexing and generics; parentheses are
calls, parameters and grouping. Locals are immutable unless declared `mut`.
There are no braces, no required semicolons, and indentation has no meaning.

## What the compiler checks

- **Ownership.** Values that own memory or other resources have exactly one
  owner and are freed when it goes out of scope. Use after move, double
  free, dangling views and iterator invalidation are compile errors.
- **Mutability.** Locals cannot change unless declared `mut`; parameters are
  read-only borrows unless marked `mut` or `own`, and a `mut` argument cannot
  alias another argument.
- **No null.** Absence is an optional type (`T?`), and errors are values
  (`-> T ! E`, `try`, `ask`, `fail`).
- **Run-time checks** for array bounds, integer overflow and lossy casts, in
  every build profile.
- **Contracts.** `require` and `ensure` clauses, compile-time asserts.
- **Tactics are checked.** `by [parallel, reduce]` on a region is accepted
  only if the code is a valid parallel reduction.

Code in `unsafe` blocks (raw pointers, manual allocation, C calls) is not
checked.

## How this book is organized

- **Guide**: install the toolchain, write a first project, and read
  complete example programs.
- **Language**: a one-page [syntax cheat sheet](syntax.md), the
  [types](types.md), [memory and ownership](memory.md), and the full
  [language reference](spec.md).
- **Library and tools**: the [standard library](stdlib.md), the
  [`vanta` command](cli.md), and every [diagnostic](diagnostics.md) with an
  example.
- **Under the hood**: how the [compiler](architecture.md) works,
  [benchmarks](benchmarks.md) and the [safety comparison](safety.md).
- **Project**: [limitations](limitations.md), the [roadmap](roadmap.md) and
  release notes.

Every Vanta example in this book is compiled, and examples that show output
are run, before each release. This book describes Vanta 0.3.

To build this book locally, install [mdBook](https://rust-lang.github.io/mdBook/)
and run `mdbook serve --open` in the repository root.
