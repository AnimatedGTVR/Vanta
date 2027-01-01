<div class="vanta-hero">
<img class="vanta-logo vanta-logo-light" src="images/vanta-logo.png" alt="Vanta">
<img class="vanta-logo vanta-logo-dark" src="images/vanta-logo-dark.png" alt="Vanta">
<p class="vanta-tagline">A fast, safe systems language that stays easy to read.</p>
<p class="vanta-sub">Native programs for Linux and Windows, with no garbage collector, no runtime and no null.</p>
<div class="vanta-buttons">
<a class="vanta-button vanta-button-primary" href="tour.html">Take the tour</a>
<a class="vanta-button" href="playground/index.html">Try it in your browser</a>
<a class="vanta-button" href="install.html">Install</a>
<a class="vanta-button" href="https://github.com/AnimatedGTVR/Vanta">GitHub</a>
</div>
</div>

# Welcome to the Vanta programming language!

Coming from the Modularity game engine? Start with [Coming from Modularity](coming-from-modularity.md), then see how Vanta is planned for [Add-ons and ModuPaks](modularity.md).

```vanta
use std.io
use std.collections [List]

type Player [
    name: String
    hp: i32 = 100
]

func rank(hp: i32) -> str
    when hp >= 100: "healthy"
    when hp > 0: "hurt"
    else: "down"

func main() -> i32 [
    mut team = List[Player]()
    team.push(Player(name: String.from("Ada")))
    team.push(Player(name: String.from("Lin"), hp: 40))
    each ref p in team.as_span() [
        io.write(p.name.as_str())
        io.write(": ")
        io.print(rank(p.hp))
    ]
    return 0
]
```

Square brackets are blocks, there are no semicolons, and indentation has no
meaning. Variables do not change unless they are declared `mut`.

## Why Vanta

<div class="vanta-cards">
<div class="vanta-card">
<h3>Safe by default</h3>
<p>Use-after-free, double free, dangling references and tasks changing the same variable are compile errors. Array bounds and integer overflow are checked at run time in every build. <a href="safety.html">What is checked.</a></p>
</div>
<div class="vanta-card">
<h3>Fast and small</h3>
<p>Compiled ahead of time to native code through C. No garbage collector, no virtual machine, no required runtime. Number crunching runs about as fast as C. <a href="benchmarks.html">Benchmarks.</a></p>
</div>
<div class="vanta-card">
<h3>Easy to read</h3>
<p>A small, regular syntax. Types are inferred for local variables, and errors are values you can see in a function's signature.</p>
</div>
<div class="vanta-card">
<h3>Helpful errors</h3>
<p>Every diagnostic has a code, points at your source, and says how to fix it. <a href="diagnostics.html">See them all.</a></p>
</div>
<div class="vanta-card">
<h3>Batteries included</h3>
<p>One <code>vanta</code> tool builds, runs, tests, formats and documents your code, manages packages, and runs a language server.</p>
</div>
<div class="vanta-card">
<h3>Talks to C</h3>
<p>Call C libraries directly, or build Vanta code into static and shared libraries that C can call.</p>
</div>
</div>

## Install in one line

Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/AnimatedGTVR/Vanta/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/AnimatedGTVR/Vanta/main/scripts/install.ps1 | iex
```

Vanta needs GCC or Clang installed. [Installing Vanta](install.md) has the
details, archives and checksums.

## Your first program

```sh
vanta new hello
cd hello
vanta run
```

Then take [the tour](tour.md): it walks through variables, functions,
loops, your own types and error handling in about 15 minutes.

## Find your way around

<div class="vanta-cards vanta-cards-links">
<a class="vanta-card" href="tour.html"><h3>A tour of Vanta</h3><p>The language, one small program at a time.</p></a>
<a class="vanta-card" href="coming-from.html"><h3>Coming from another language</h3><p>Vanta next to C#, Lua, C, C++, Rust, Go, Zig, Odin and more.</p></a>
<a class="vanta-card" href="coming-from-modularity.html"><h3>Coming from Modularity</h3><p>Where Vanta fits in Add-ons and ModuPaks.</p></a>
<a class="vanta-card" href="getting-started.html"><h3>Your first project</h3><p>Projects, tests and the <code>vanta</code> command.</p></a>
<a class="vanta-card" href="examples.html"><h3>Example programs</h3><p>Ten complete programs to read and run.</p></a>
<a class="vanta-card" href="syntax.html"><h3>Cheat sheet</h3><p>Every construct with an example, on one page.</p></a>
<a class="vanta-card" href="std/index.html"><h3>Standard library API</h3><p>Every type and function: collections, strings, files, time, threads, networking.</p></a>
<a class="vanta-card" href="spec.html"><h3>Language reference</h3><p>The exact rules, when you need them.</p></a>
<a class="vanta-card" href="news.html"><h3>News</h3><p>What is new in Vanta 0.2.</p></a>
</div>

Vanta is young: version 0.2. The language will still change before 1.0, and
[the limitations page](limitations.md) lists what is missing today. Every
code example on this site is compiled and run before each release.
