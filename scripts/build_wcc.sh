#!/usr/bin/env bash
# Builds the playground's C compiler: wcc from xcc (https://github.com/tyfkda/xcc,
# MIT license), as WebAssembly, with the files it needs, into
# target/book/playground/wcc:
#   cc.wasm          the C compiler (wcc built by itself)
#   wcc-files.json   /usr/include and /usr/lib for it, with the Vanta runtime
#                    (vanta_rt.h, and vanta_rt.c compiled ahead of time)
#   LICENSE-xcc.txt
# Needs git, make, a C compiler and llvm-ar. Run after scripts/build_playground.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

XCC_REPO=https://github.com/tyfkda/xcc
XCC_COMMIT=10d18d950cece4d85e810dee8e0bed24c76b6e46
xcc="${XCC_DIR:-target/xcc}"

if [ ! -f "$xcc/.vanta-commit" ] || [ "$(cat "$xcc/.vanta-commit")" != "$XCC_COMMIT" ]; then
    rm -rf "$xcc"
    git init -q "$xcc"
    git -C "$xcc" fetch -q --depth 1 "$XCC_REPO" "$XCC_COMMIT"
    git -C "$xcc" checkout -q FETCH_HEAD
    echo "$XCC_COMMIT" > "$xcc/.vanta-commit"
fi

jobs="$(nproc 2>/dev/null || echo 4)"
make -C "$xcc" -j"$jobs" wcc >/dev/null
make -C "$xcc" -j"$jobs" wcc-gen2 >/dev/null

out=target/book/playground/wcc
rm -rf "$out"
mkdir -p "$out"
cp "$xcc/cc.wasm" "$out/cc.wasm"
cp "$xcc/LICENSE" "$out/LICENSE-xcc.txt"

# The runtime, compiled once here instead of on every run in the browser.
"$xcc/wcc" -c -o "$out/vanta_rt.o" runtime/vanta_rt.c 2>/dev/null

python3 - "$xcc" "$out" <<'PY'
import base64, json, os, sys
xcc, out = sys.argv[1], sys.argv[2]
files = {}
def add(path, src):
    with open(src, "rb") as f:
        files[path] = base64.b64encode(f.read()).decode()
for root, _, names in os.walk(os.path.join(xcc, "include")):
    for n in names:
        if n.endswith(".h"):
            src = os.path.join(root, n)
            add("/usr/include/" + os.path.relpath(src, os.path.join(xcc, "include")).replace(os.sep, "/"), src)
add("/usr/include/wasi.h", os.path.join(xcc, "libsrc/_wasm/wasi.h"))
add("/usr/include/vanta_rt.h", "runtime/vanta_rt.h")
for lib in ("wcrt0.a", "wlibc.a"):
    add("/usr/lib/" + lib, os.path.join(xcc, "lib", lib))
add("/usr/lib/vanta_rt.o", os.path.join(out, "vanta_rt.o"))
os.remove(os.path.join(out, "vanta_rt.o"))
with open(os.path.join(out, "wcc-files.json"), "w") as f:
    json.dump(files, f, separators=(",", ":"))
PY
echo "C compiler built in $out ($(du -k "$out/cc.wasm" | cut -f1) KB, files $(du -k "$out/wcc-files.json" | cut -f1) KB)"
