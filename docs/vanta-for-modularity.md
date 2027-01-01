# Vanta for Modularity

![The Vanta logo](images/vanta-logo.png)

**Vanta is a compiled programming language for native programs.** Its goal is
to make systems code readable while checking ownership, types, and errors
before a program runs. Vanta uses square brackets for blocks, infers local
types where it can, and keeps exact-width types such as `i32` and `f64` when
they matter.

## What it looks like

This is a standalone program you can run today with `vanta run hello.va`:

```vanta
using std.io

func greeting(name: string) -> string [
    return name
]

func main() -> i32 [
    mut visits: int = 0
    each _ in 0..3 [
        visits += 1
    ]
    io.write("Hello, ")
    io.print(greeting("Modularity"))
    io.print(visits)
    return 0
]
```

`string` is a read-only text view, `int` is a convenient name for `i64`, and
`mut` marks a value that changes. The compiler also accepts explicit numeric
types and the owned `String` type.

## How Modularity will use it

Vanta is planned for **Add-ons** that extend Modularity and **ModuPaks** that
package features for projects. The intended path is to write Vanta source,
compile it to a native library, include that library in a ModuPak, and connect
it to the engine through a defined C interface. Modularity's editor can show
Vanta compiler diagnostics during development.

![The Modularity editor](images/modularity-current-editor.png)

The engine integration is still in progress. The registration API, ModuPak
metadata, and exact editor commands have not been finalized. See the
[hookup checklist](coming-from-modularity.md#integration-checklist-for-modularity-developers)
for the decisions needed to make Add-ons load.

## Where to go next

- [Take the Vanta tour](tour.md) to learn the language.
- [Coming from Modularity](coming-from-modularity.md) covers the integration.
- [Vanta 0.30 work in progress](v0.30.md) tracks upcoming syntax and dependency
  changes.
