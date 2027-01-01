<div class="vanta-hero">
<img class="vanta-logo vanta-logo-light" src="images/vanta-logo.png" alt="Vanta">
<img class="vanta-logo vanta-logo-dark" src="images/vanta-logo-dark.png" alt="Vanta">
<p class="vanta-tagline">A fast, safe systems language that stays easy to read.</p>
<p class="vanta-sub">Native programs for Linux and Windows, with no garbage collector, no runtime and no null.</p>
<div class="vanta-buttons">
<a class="vanta-button vanta-button-primary" href="tour.html">Take the tour</a>
<a class="vanta-button" href="playground/index.html">Try it in your browser</a>
<a class="vanta-button" href="install.html">Install</a>
<a class="vanta-button" href="https://github.com/XenoTechWorks/Vanta">GitHub</a>
</div>
</div>

# Welcome to the Vanta programming language!

Coming from the Modularity game engine? Read [Coming from Modularity?](coming-from-modularity.md) for the language and integration plan.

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
<p class="vanta-card-title">Safe by default</p>
<p>Use-after-free, double free, dangling references and tasks changing the same variable are compile errors. Array bounds and integer overflow are checked at run time in every build. <a href="safety.html">What is checked.</a></p>
</div>
<div class="vanta-card">
<p class="vanta-card-title">Fast and small</p>
<p>Compiled ahead of time to native code through C. No garbage collector, no virtual machine, no required runtime. Number crunching runs about as fast as C. <a href="benchmarks.html">Benchmarks.</a></p>
</div>
<div class="vanta-card">
<p class="vanta-card-title">Easy to read</p>
<p>A small, regular syntax. Types are inferred for local variables, and errors are values you can see in a function's signature.</p>
</div>
<div class="vanta-card">
<p class="vanta-card-title">Helpful errors</p>
<p>Every diagnostic has a code, points at your source, and says how to fix it. <a href="diagnostics.html">See them all.</a></p>
</div>
<div class="vanta-card">
<p class="vanta-card-title">Batteries included</p>
<p>One <code>vanta</code> tool builds, runs, tests, formats and documents your code, manages packages, and runs a language server.</p>
</div>
<div class="vanta-card">
<p class="vanta-card-title">Talks to C</p>
<p>Call C libraries directly, or build Vanta code into static and shared libraries that C can call.</p>
</div>
</div>

## Install in one line

Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/XenoTechWorks/Vanta/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/XenoTechWorks/Vanta/main/scripts/install.ps1 | iex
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
<a class="vanta-card" href="tour.html"><p class="vanta-card-title">A tour of Vanta</p><p>The language, one small program at a time.</p></a>
<a class="vanta-card" href="coming-from.html"><p class="vanta-card-title">Coming from another language</p><p>Vanta next to C#, Lua, C, C++, Rust, Go, Zig, Odin and more.</p></a>
<a class="vanta-card" href="coming-from-modularity.html"><p class="vanta-card-title">Coming from Modularity?</p><p>What Vanta is and how Add-on and ModuPak integration is planned.</p></a>
<a class="vanta-card" href="getting-started.html"><p class="vanta-card-title">Your first project</p><p>Projects, tests and the <code>vanta</code> command.</p></a>
<a class="vanta-card" href="examples.html"><p class="vanta-card-title">Example programs</p><p>Ten complete programs to read and run.</p></a>
<a class="vanta-card" href="syntax.html"><p class="vanta-card-title">Cheat sheet</p><p>Every construct with an example, on one page.</p></a>
<a class="vanta-card" href="std/index.html"><p class="vanta-card-title">Standard library API</p><p>Every type and function: collections, strings, files, time, threads, networking.</p></a>
<a class="vanta-card" href="spec.html"><p class="vanta-card-title">Language reference</p><p>The exact rules, when you need them.</p></a>
<a class="vanta-card" href="news.html"><p class="vanta-card-title">News</p><p>What is new in Vanta 0.2.</p></a>
</div>

Vanta is young: version 0.2. The language will still change before 1.0, and
[the limitations page](limitations.md) lists what is missing today. Every
code example on this site is compiled and run before each release.
