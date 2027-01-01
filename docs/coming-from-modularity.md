# Coming from Modularity?

![The Vanta logo](images/vanta-logo.png)

[Modularity](https://www.moduengine.xyz/) is a game engine with a native C++
runtime, built-in editor, and package workflow. Its [7.0 R1 release](https://pak.moduengine.xyz/Tareno-Labs-LLC/Modularity/releases/tag/Modularity-7.0-R1)
recommends ModuCPP for gameplay scripting and also offers lower-level native
integration and ModuPak packaging.

![The Modularity editor](images/modularity-current-editor.png)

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

Vanta is planned as an option for **Add-ons** and **ModuPaks**. The intended
workflow is to build Vanta source as a native library, connect it to the engine
through a defined C interface, and package it with ModuPak content. Integration
is in progress: Vanta-specific Add-on APIs, ModuPak metadata, and editor build
commands are not released yet. This example is a standalone program, not an
engine Add-on.

![ModuPak Manager icon](images/modupak-manager-icon.png)

## Hookup checklist

1. Choose where Add-ons and ModuPaks declare Vanta source and dependencies.
2. Choose a shared library output path. `vanta build --shared` already builds
   shared libraries.
3. Define C ABI symbols for registration, startup, update, and shutdown,
   including ownership and error rules.
4. Connect `vanta check` and `vanta build` diagnostics to the editor.
5. Decide whether ModuPaks carry source, prebuilt per-platform libraries, or
   both, and how they include `vanta.lock`.
6. Define callback release and object ownership during Add-on unload/reload.

| Engine handbook decision | State |
|---|---|
| Source directory and dependency manifest | Pending |
| ModuPak metadata for a Vanta library | Pending |
| Registration symbol and ABI version | Pending |
| Engine bindings or headers | Pending |
| Supported targets and binary paths | Pending |
| Hot reload and shutdown order | Pending |

## Modularity at a glance

<div class="modu-grid">
<figure><img src="images/modularity-landscape.jpg" alt="A 2D game scene"><figcaption>2D scene</figcaption></figure>
<figure><img src="images/modularity-3d-scene.jpg" alt="A 3D game scene"><figcaption>3D scene</figcaption></figure>
<figure><img src="images/modularity-3d-editor.jpg" alt="The animation editor"><figcaption>Animation editor</figcaption></figure>
<figure><img src="images/modularity-sprite-editor.jpg" alt="The sprite editor"><figcaption>Sprite editor</figcaption></figure>
</div>

<style>
.modu-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 14px; }
.modu-grid figure { margin: 0; }
.modu-grid img { width: 100%; border-radius: 6px; display: block; }
.modu-grid figcaption { font-size: 0.9em; opacity: 0.8; margin-top: 4px; text-align: center; }
</style>

## Learn more

Try the [playground](playground.md), read [the Vanta tour](tour.md), or
[install Vanta](install.md). See the [Vanta 0.30 work page](v0.30.md) for
syntax and package changes underway.

Modularity: [website](https://www.moduengine.xyz/),
[handbook](https://www.moduengine.xyz/docs), and
[source code](https://github.com/Tareno-Labs-LLC/Modularity).
