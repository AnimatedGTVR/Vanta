# Playground

<div class="vanta-buttons">
<a class="vanta-button vanta-button-primary" href="playground/index.html">Open the playground</a>
</div>

The playground is a Vanta editor in your browser: write a program, see
errors as you type, and **run it**. Nothing to install, and nothing is sent
to a server.

- **Run** (Ctrl+Enter) compiles your program and runs it in the page.
  Programs that read input get it from the **Input** box.
- **Errors as you type.** The same checks and messages as `vanta build`:
  types, ownership, `mut`, missing `match` arms. Click an error to jump to it.
- **Format** your code the way `vanta fmt` does.
- **Show C** shows the C code your program compiles to.
- **Share** copies a link with your code in it.
- **Examples** from the tour, and one with mistakes on purpose.

## How it works

Everything happens in your browser, in WebAssembly:

1. The Vanta compiler, built to WebAssembly, checks the program and turns it
   into C, just as `vanta build` does.
2. A C compiler that also runs in the page,
   [wcc from xcc](https://github.com/tyfkda/xcc), compiles that C to
   WebAssembly, together with the Vanta runtime.
3. The browser runs the result, in a background worker, so a program that
   loops forever cannot freeze the page: press **Stop**, or it stops after
   30 seconds.

## What is different from your computer

The browser is a sandbox, so some of the standard library cannot do its job:

| Module | In the playground |
|---|---|
| `std.fs` | works on temporary files in memory, which disappear when the program ends |
| `std.process`, `std.net` | not available: running programs and network connections fail with an error |
| `std.env` | no environment variables; the current directory is `/` |
| `std.thread`, `spawn`, `[parallel]` | work, but run one after another on one thread |

Programs also run slower than when compiled natively with GCC or Clang, since
wcc does not optimize much. For speed, or for files, network and processes,
[install Vanta](install.md); it takes a minute.
