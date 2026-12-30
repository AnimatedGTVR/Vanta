# Vanta for VS Code

Support for the [Vanta](https://animatedgtvr.github.io/Vanta/) programming
language in `.va` files:

- syntax highlighting, bracket matching and comment toggling
- errors and warnings: syntax errors as you type, the full type and ownership
  check when you save
- hover: signatures and documentation, and short explanations of keywords
- completion, including members after `.` and modules after `use std.`
- go to definition, also into the standard library
- outline and formatting (**Format Document** runs the same formatter as
  `vanta fmt`)

The extension runs `vanta lsp`, so Vanta must be installed: see
[Install](https://animatedgtvr.github.io/Vanta/install.html). If `vanta` is not
on your PATH, set **Vanta: Path** (`vanta.path`) to the full path of the
program.
