# Installing Vanta

Vanta 0.1.0 runs on **Linux x86-64** (glibc 2.34 or newer: Ubuntu 22.04,
Debian 12, Fedora 35, RHEL 9 or later; CI tests on Ubuntu 22.04 and 24.04)
and **Windows x86-64** (Windows 10 or later; CI tests on Windows Server
2025). Both are first-class: every release is built, tested and smoke-tested
on both.

Vanta compiles your program to C and then calls a C compiler to produce the
native executable, so you also need **GCC or Clang**:

| platform | supported C compilers |
|---|---|
| Linux | GCC 9+ or Clang 12+ (`cc`, `gcc` or `clang` on `PATH`) |
| Windows | MinGW-w64 GCC (preferred) or Clang/LLVM; MSVC `cl.exe` is not supported in 0.2 |

Set `VANTA_CC` (or `cc` in `vanta.toml`) to choose a specific compiler.

## Linux

Download and verify the latest release, then install it to
`~/.local/share/vanta` with a `vanta` link in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/XenoTechWorks/Vanta/main/scripts/install.sh | sh
```

The script checks the archive against the release's `SHA256SUMS` file before
installing anything. It does not edit your shell profile. If `~/.local/bin`
is not on your `PATH`, add it.

To install by hand instead:

```sh
curl -fLO https://github.com/XenoTechWorks/Vanta/releases/download/v0.1.0/vanta-0.1.0-x86_64-linux.tar.gz
curl -fLO https://github.com/XenoTechWorks/Vanta/releases/download/v0.1.0/SHA256SUMS
sha256sum -c --ignore-missing SHA256SUMS
tar -xzf vanta-0.1.0-x86_64-linux.tar.gz
./vanta-0.1.0-x86_64-linux/install.sh        # or use bin/vanta directly from this folder
```

Install a C compiler if you do not have one, for example
`sudo apt install gcc` (Debian, Ubuntu), `sudo dnf install gcc` (Fedora) or
`sudo pacman -S gcc` (Arch).

Options for `install.sh`: `VANTA_VERSION`, `VANTA_PREFIX` (install folder) and
`VANTA_BIN_DIR` (where the `vanta` link goes).

## Windows

In PowerShell:

```powershell
irm https://raw.githubusercontent.com/XenoTechWorks/Vanta/main/scripts/install.ps1 | iex
```

This downloads `vanta-0.1.0-x86_64-windows.zip`, verifies its SHA-256
checksum, installs it to `%LOCALAPPDATA%\Programs\Vanta` and adds its `bin`
folder to your user `PATH`. Open a new terminal afterwards.

To install by hand, download the zip and `SHA256SUMS` from the release page,
compare `Get-FileHash vanta-0.1.0-x86_64-windows.zip` with the listed value,
extract it and run `install.ps1`, or use `bin\vanta.exe` directly.

Install a C compiler:

```powershell
winget install BrechtSanders.WinLibs.POSIX.UCRT    # MinGW-w64 GCC
# or
winget install LLVM.LLVM                            # Clang
```

## Check the installation

```sh
vanta version
vanta new hello
cd hello
vanta run
```

`vanta run` should print `Hello from hello!`. If it reports `no C compiler
found`, install one of the compilers above or set `VANTA_CC`.

## Editor setup

**VS Code:** download `vanta-vscode-<version>.vsix` from the
[releases page](https://github.com/XenoTechWorks/Vanta/releases) and install it
with **Extensions: Install from VSIX...** in the command palette. You get
highlighting, errors as you type, hover, completion, go to definition and
formatting.

**Other editors:** any editor with a language server client can run
`vanta lsp`; Vim syntax files are in `editors/vim`. See
[editors/README.md](https://github.com/XenoTechWorks/Vanta/blob/main/editors/README.md)
for Neovim, Helix and others.

## Portable use

The archives are self-contained. `bin/vanta` finds the standard library and
runtime in the folders next to `bin/` (or in `VANTA_ROOT`), so an extracted
archive works from any location without installation.

Contents of an archive:

```text
bin/vanta            the compiler, package manager and tools
stdlib/              the standard library (use std.*)
runtime/             the C runtime linked into programs
packages/            the bundled source library (srclib)
editors/             the VS Code extension and Vim syntax files
examples/  docs/     examples and documentation
install.sh | install.ps1
```

## Building from source

You need Rust 1.85 or newer and a C compiler.

```sh
git clone https://github.com/XenoTechWorks/Vanta
cd Vanta
cargo build --release
./target/release/vanta version
```

A binary built in a source checkout uses the checkout's `stdlib/` and
`runtime/` directly. `python3 scripts/package.py` produces the same archive
as a release.

## Cross-compiling

From Linux, `vanta build --target x86_64-windows` produces Windows
executables when the MinGW-w64 cross compiler (`x86_64-w64-mingw32-gcc`) is
installed, for example with `sudo apt install gcc-mingw-w64-x86-64`.

## Uninstalling

Delete the install folder (`~/.local/share/vanta` and the `~/.local/bin/vanta`
link, or `%LOCALAPPDATA%\Programs\Vanta` and its `PATH` entry) and, if you
want, the package cache and settings in `~/.vanta` (`%USERPROFILE%\.vanta`).
