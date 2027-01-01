# Coming from Modularity

![Modularity icon](images/modularity-icon.png)

Modularity is a game engine with an editor, native runtime, and packages.
Vanta is planned as a language for **Add-ons** and **ModuPaks** in that
ecosystem. The integration is in progress; there is no released Vanta Add-on
template or stable engine API yet.

![The current Modularity editor](images/modularity-current-editor.png)

## Where Vanta fits

An Add-on extends the editor or engine. A ModuPak packages features and assets
for a project. The goal is to let Vanta source participate in both workflows,
with native code and explicit package dependencies. The exact entry points,
build steps, and engine API will be documented when integration is runnable.

<p><img src="images/modupak-manager-icon.png" alt="ModuPak Manager icon" width="32" height="32"> The ModuPak Manager is part of Modularity's editor.</p>

## Start with Vanta today

This small program runs with the current compiler:

```vanta
using std.io

func main() -> i32 [
    name: string = "Modularity"
    io.write("Hello from ")
    io.print(name)
    return 0
]
```

Save it as `hello.va`, then run `vanta run hello.va`. The `string` name is a
read-only text view; use `String` for owned, growable text. Use `int` and
`float` for ordinary numeric signatures, and sized types such as `i32` or
`f32` for a specific engine ABI.

Read [Vanta in Modularity](modularity.md) for the integration plan and the
[v0.30 work page](v0.30.md) for syntax and package changes underway.

## Integration checklist for Modularity developers

Use this as the contract to fill in while connecting the two projects. The
names below describe responsibilities, not APIs that already exist.

1. **Package discovery:** decide where a ModuPak or Add-on lists its Vanta
   sources and dependency manifest. Pass that directory to `vanta build`.
2. **Build output:** choose a shared-library artifact and a stable location
   inside the ModuPak. `vanta build --shared` already creates a native library
   for a library project; the engine must load the artifact for its platform.
3. **Entry points:** define a small C ABI for registration, startup, update,
   and shutdown. Vanta supports `export` and `extern` declarations for C
   interop. Specify symbol names, parameter types, ownership, and error
   reporting before writing an example Add-on.
4. **Editor feedback:** invoke `vanta check` for diagnostics and `vanta build`
   for output. Display the compiler's file, line, and error code in the editor.
   The VS Code extension and `vanta lsp` already serve standalone editing.
5. **Packaging:** include the compiled library, Vanta source where desired,
   and `vanta.lock` in the ModuPak. Keep separate binaries for each target
   platform. Decide whether users compile locally or receive prebuilt files.
6. **Lifecycle:** unload or restart an Add-on only after the engine has released
   callbacks and values it owns. Document which side owns each object crossing
   the C boundary.

### Decisions to record in the engine handbook

| Decision | Fill in when implemented |
|---|---|
| Add-on source directory and manifest location | Pending |
| ModuPak metadata key for a Vanta library | Pending |
| Exported registration symbol and ABI version | Pending |
| Engine API headers or bindings supplied to Vanta | Pending |
| Build targets and where binaries are placed | Pending |
| Hot reload and shutdown order | Pending |

Until these are defined, the example above is a standalone Vanta program, not
an engine Add-on. This avoids suggesting an integration command that cannot
run yet.
