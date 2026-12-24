# Editor support

## VS Code

`editors/vscode` is a VS Code extension with syntax highlighting, bracket
matching and comment toggling for `.va` files. To install it from source:

```sh
# Linux and macOS
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/vanta-0.1.0
```

```powershell
# Windows (PowerShell)
New-Item -ItemType Junction -Path "$env:USERPROFILE\.vscode\extensions\vanta-0.1.0" -Target "$PWD\editors\vscode"
```

Restart VS Code afterwards. The extension does not start the language server
in 0.1; any editor with a generic LSP client can run `vanta lsp` (see below).

## Vim and Neovim

```sh
mkdir -p ~/.vim/syntax ~/.vim/ftdetect
cp editors/vim/syntax/vanta.vim ~/.vim/syntax/
cp editors/vim/ftdetect/vanta.vim ~/.vim/ftdetect/
```

For Neovim use `~/.config/nvim/` instead of `~/.vim/`.

## Language server

`vanta lsp` speaks the Language Server Protocol over stdin and stdout. In 0.1
it provides diagnostics (syntax errors while typing, the full type and
ownership check on open and save), document symbols, formatting, and go to
definition for top-level items in the same file. Hover and completion are
planned.

Neovim (0.11+):

```lua
vim.lsp.config('vanta', { cmd = { 'vanta', 'lsp' }, filetypes = { 'vanta' }, root_markers = { 'vanta.toml', '.git' } })
vim.lsp.enable('vanta')
```

Helix (`languages.toml`):

```toml
[language-server.vanta]
command = "vanta"
args = ["lsp"]

[[language]]
name = "vanta"
scope = "source.vanta"
file-types = ["va"]
roots = ["vanta.toml"]
comment-token = "//"
indent = { tab-width = 4, unit = "    " }
language-servers = ["vanta"]
```
