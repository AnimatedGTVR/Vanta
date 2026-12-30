# Editor support

## VS Code

`editors/vscode` is the VS Code extension: syntax highlighting, errors as you
type, hover, completion, go to definition, outline and formatting. It runs
`vanta lsp`, so install Vanta first.

**From a release:** download `vanta-vscode-<version>.vsix` from the
[releases page](https://github.com/AnimatedGTVR/Vanta/releases), then in VS
Code run **Extensions: Install from VSIX...** from the command palette, or:

```sh
code --install-extension vanta-vscode-0.2.0.vsix
```

**From source** (needs Node.js):

```sh
cd editors/vscode
npm install
npx @vscode/vsce package --out vanta.vsix
code --install-extension vanta.vsix
```

If `vanta` is not on your PATH, set **Vanta: Path** (`vanta.path`) in the
settings to the full path of the program. **Vanta: Restart Language Server**
restarts it after you install a new version.

## Vim and Neovim

```sh
mkdir -p ~/.vim/syntax ~/.vim/ftdetect
cp editors/vim/syntax/vanta.vim ~/.vim/syntax/
cp editors/vim/ftdetect/vanta.vim ~/.vim/ftdetect/
```

For Neovim use `~/.config/nvim/` instead of `~/.vim/`.

## Language server

`vanta lsp` speaks the Language Server Protocol over stdin and stdout. It
provides diagnostics (syntax errors while typing, the full type and
ownership check on open and save), document symbols, formatting, hover
(signatures, docs and keyword explanations), completion (after `.` too) and
go to definition, also into imported modules and the standard library.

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
