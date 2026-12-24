#!/usr/bin/env python3
"""Builds a portable Vanta toolchain archive from a release build.

    cargo build --release --locked
    python3 scripts/package.py [--target x86_64-linux|x86_64-windows] [--out dist]

Produces dist/vanta-<version>-<target>.tar.gz (Linux) or .zip (Windows):

    vanta-<version>-<target>/
        bin/vanta[.exe]
        stdlib/  runtime/  packages/  editors/  examples/  docs/
        install.sh | install.ps1
        README.md  LICENSE  CHANGELOG.md
"""

import argparse
import os
import platform
import shutil
import re
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIRS = ["stdlib", "runtime", "packages", "editors", "examples", "docs", "templates"]
FILES = ["README.md", "LICENSE", "CHANGELOG.md"]
SKIP = {"build", ".work", "__pycache__"}


def host_target():
    arch = "aarch64" if platform.machine().lower() in ("arm64", "aarch64") else "x86_64"
    return f"{arch}-{'windows' if os.name == 'nt' else 'linux'}"


def copy_tree(src, dst):
    for path in sorted(src.rglob("*")):
        rel = path.relative_to(src)
        if any(part in SKIP or part.startswith(".") for part in rel.parts):
            continue
        out = dst / rel
        if path.is_dir():
            out.mkdir(parents=True, exist_ok=True)
        else:
            out.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default=host_target())
    ap.add_argument("--out", default=str(ROOT / "dist"))
    ap.add_argument("--binary", help="path to the vanta binary (default: target/release)")
    args = ap.parse_args()

    # A regular expression instead of tomllib, which needs Python 3.11.
    version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
    windows = args.target.endswith("windows")
    exe = "vanta.exe" if windows else "vanta"
    binary = Path(args.binary) if args.binary else ROOT / "target" / "release" / exe
    if not binary.is_file():
        sys.exit(f"{binary} not found: run `cargo build --release --locked` first")

    name = f"vanta-{version}-{args.target}"
    out = Path(args.out)
    stage = out / name
    shutil.rmtree(stage, ignore_errors=True)
    (stage / "bin").mkdir(parents=True)
    shutil.copy2(binary, stage / "bin" / exe)
    if not windows:
        os.chmod(stage / "bin" / exe, 0o755)
    for d in DIRS:
        if (ROOT / d).is_dir():
            copy_tree(ROOT / d, stage / d)
    for f in FILES:
        if (ROOT / f).is_file():
            shutil.copy2(ROOT / f, stage / f)
    installer = "install.ps1" if windows else "install.sh"
    shutil.copy2(ROOT / "scripts" / installer, stage / installer)
    if not windows:
        os.chmod(stage / installer, 0o755)

    if windows:
        archive = out / f"{name}.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for p in sorted(stage.rglob("*")):
                z.write(p, p.relative_to(out).as_posix())
    else:
        archive = out / f"{name}.tar.gz"

        def normalize(info):
            info.uid = info.gid = 0
            info.uname = info.gname = ""
            return info

        with tarfile.open(archive, "w:gz", compresslevel=9) as t:
            t.add(stage, arcname=name, filter=normalize)
    print(archive)


if __name__ == "__main__":
    main()
