# Coming from Modularity?

<img class="vanta-logo vanta-logo-light" src="images/vanta-logo.png" alt="Vanta" width="460">
<img class="vanta-logo vanta-logo-dark" src="images/vanta-logo-dark.png" alt="Vanta" width="460">

[Modularity](https://www.moduengine.xyz/) is a game engine with a native C++
runtime, built-in editor, and package workflow. Its [7.0 R1 release](https://pak.moduengine.xyz/Tareno-Labs-LLC/Modularity/releases/tag/Modularity-7.0-R1)
recommends ModuCPP for gameplay scripting and also offers lower-level native
integration and ModuPak packaging.

## What's new in Modularity 7.0-R1

Released on January 1, 2027, 7.0-R1 introduces streamed worlds, terrain
sculpting, baked lighting and live collaboration. Start with a 2D or 3D
template, build scenes together and export to desktop or Android.

[Modu-Hub](https://www.moduengine.xyz/) is the new way to download engine
versions and manage projects. Download it from the official website.
Windows users are encouraged to report startup and stability issues.

ModuCPP remains the recommended gameplay scripting language. It transpiles
to native C++ and exposes public fields in the editor inspector. See the
[ModuCPP manual](https://github.com/Tareno-Labs-LLC/Modularity/tree/main/docs/moducpp/manual)
for current scripting guidance.

## What Vanta is

Vanta is a compiled systems programming language for native programs. It
checks types, ownership, and error handling before a program runs. Blocks use
square brackets, local types can be inferred, and explicit types such as
`i32` and `f64` remain available when their widths matter.

## What Vanta looks like

This standalone program works with the current Vanta compiler:

```vanta
using std.io

func greeting(name: string) -> string [ return name ]

func main() -> i32 [
    mut visits: int = 0
    each _ in 0..3 [ visits += 1 ]
    io.write("Hello, ")
    io.print(greeting("Modularity"))
    io.print(visits)
    return 0
]
```

Save it as `hello.va` and run `vanta run hello.va`. `string` is a read-only
text view and `int` aliases `i64`; use `String` for owned, growable text.

## How Modularity plans to use Vanta

Vanta integration is planned for **Modularity 7.1**, as an option for **Add-ons** and **ModuPaks**. It is not available in Modularity 7.0-R1. The intended
workflow is to build Vanta source as a native library, connect it to the engine
through a defined C interface, and package it with ModuPak content. Integration
is in progress: Vanta-specific Add-on APIs, ModuPak metadata, and editor build
commands are not released yet. This example is a standalone program, not an
engine Add-on.

![ModuPak Manager icon](images/modupak-manager-icon.png)

## Moving from ModuCPP to Vanta

ModuCPP is intended for gameplay scripting. Vanta is a separate compiled
language for native code, not a replacement for existing gameplay scripts.

| Concept | Vanta |
|---|---|
| Code blocks | Square brackets: `[ ... ]` |
| Variables | Immutable by default; use `mut` to allow changes |
| Functions | `func name(value: int) -> int [ return value ]` |
| Iteration | `each i in 0..3 [ ... ]` |
| Imports | `using std.io` (currently equivalent to `use std.io`) |
| Text | `string` for a read-only view, `String` for owned text |

## Getting ready for Add-ons and ModuPaks

1. [Install Vanta](install.md) and run the standalone example above.
2. Read the [language tour](tour.md) and [ownership guide](memory.md).
3. Learn to check and build projects in the [CLI guide](cli.md).

The compiler supports shared libraries with `vanta build --shared`.
Engine-specific registration, bindings, packaging and lifecycle APIs are
still planned. Continue using ModuCPP for existing gameplay scripts until
the Vanta integration is available in the planned 7.1 release.

## Explore the engine

For current editor visuals and feature demonstrations, visit the
[official Modularity website](https://www.moduengine.xyz/) and the
[7.0-R1 release page](https://pak.moduengine.xyz/Tareno-Labs-LLC/Modularity/releases/tag/Modularity-7.0-R1).

- [World streaming](https://github.com/Tareno-Labs-LLC/Modularity/blob/main/docs/World.md)
- [Terrain](https://github.com/Tareno-Labs-LLC/Modularity/blob/main/docs/Terrain.md)
- [Baked lighting](https://github.com/Tareno-Labs-LLC/Modularity/blob/main/docs/BakedGI.md)

## Learn more

Try the [playground](playground.md), read [the Vanta tour](tour.md), or
[install Vanta](install.md). See the [Vanta 0.30 work page](v0.30.md) for
syntax and package changes underway.

Modularity: [website](https://www.moduengine.xyz/),
[handbook](https://www.moduengine.xyz/docs), and
[source code](https://github.com/Tareno-Labs-LLC/Modularity).
