# Playground

<div class="vanta-buttons">
<a class="vanta-button vanta-button-primary" href="playground/index.html">Open the playground</a>
</div>

The playground is a Vanta editor in your browser. Nothing to install: the
real Vanta compiler runs inside the page, built to WebAssembly.

- **Errors as you type.** The same checks and messages as `vanta build`:
  types, ownership, `mut`, missing `match` arms. Click an error to jump to it.
- **Format** your code the way `vanta fmt` does.
- **Show C** shows the C code your program compiles to.
- **Share** copies a link with your code in it.
- **Examples** from the tour, and one with mistakes on purpose.

The playground cannot *run* programs: Vanta compiles to C, and running needs
a C compiler, which is too big to put in a web page. To run them,
[install Vanta](install.md); it takes a minute.
