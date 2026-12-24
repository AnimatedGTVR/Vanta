# Source library (srclib)

Packages bundled with the toolchain. They form the built-in registry
`srclib`, which works offline: `vanta add <name>` adds the newest version
here to a project, and `vanta search <query>` lists them. Each directory
`<name>-<version>/` is one immutable package version; a new version is a new
directory. Checksums are computed from the files and recorded in the
project's `vanta.lock`.

| package | version | contents |
|---|---|---|
| `geometry` | 0.1.0 | `Vec2`, `Vec3`, dot and cross products, lengths, `triangle_area` |
| `argparse` | 0.1.0 | flags, options (`-o x`, `--out=x`), positionals, `--` |
| `jsonwrite` | 0.1.0 | incremental JSON writer with RFC 8259 string escaping |

Each package has tests: `cd packages/geometry-0.1.0 && vanta test`.

There is no public online registry for Vanta 0.1. Other packages can be used
through `path` and `git` dependencies, or a private registry (see
`docs/packages.md`).
