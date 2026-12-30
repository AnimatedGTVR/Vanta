# Vanta in Modularity

[Modularity](https://www.moduengine.xyz/) (also called **ModuEngine**) is a
game engine for 2D and 3D games. It has a built-in editor, a native C++
runtime, physics, animation, audio, and a package-based workflow where
projects pick the features and tools they need.

**Modularity is going to use Vanta for plugins.** It will be the first big
home for the language: the place where Vanta gets used for real work every
day.

> This is planned, not released yet. This page will explain how to write a
> plugin once the integration is out. Follow the [news](news.md) for it.

## Why Vanta fits a game engine

- **It compiles to native code.** A Vanta plugin runs at the same speed as
  the engine's own C++, with no interpreter or garbage collector, so it can
  run every frame without causing hitches.
- **It talks to C directly.** Vanta calls C functions and can be called from
  C, which is how an engine and its plugins talk to each other.
- **It catches mistakes before the game runs.** Memory is managed by
  ownership, values cannot change unless they are `mut`, every `match`
  covers every case, and errors must be handled: a broken plugin is a
  compile error, not a crash in the middle of a play session.
- **It is easy to read.** Plugins are often written by people who are
  designers or artists first and programmers second.
- **Fast loops are built in.** `[parallel]` loops spread work over every
  CPU core, which suits work like updating thousands of objects at once.

## Try Vanta now

Plugins are not out yet, but the language is. Try it in the
[playground](playground.md) without installing anything, take the
[tour](tour.md), or [install Vanta](install.md).

Modularity itself: [website](https://www.moduengine.xyz/),
[handbook](https://www.moduengine.xyz/docs) and
[source code](https://github.com/Tareno-Labs-LLC/Modularity).
