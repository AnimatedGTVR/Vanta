#!/usr/bin/env bash
# Builds the browser playground into target/book/playground: the compiler as
# WebAssembly (playground/) and the page (playground/web/).
# Needs the wasm32-unknown-unknown Rust target:
#   rustup target add wasm32-unknown-unknown
# Run after mdbook build (the page uses the book's highlight.js).
set -euo pipefail
cd "$(dirname "$0")/.."

(cd playground && cargo build --release --quiet --target wasm32-unknown-unknown)

out=target/book/playground
rm -rf "$out"
mkdir -p "$out"
cp playground/web/* "$out/"
cp playground/target/wasm32-unknown-unknown/release/vanta_playground.wasm "$out/"
cp docs/theme/vanta-highlight.js "$out/"
# mdBook names its files with a content hash: highlight-<hash>.js.
cp target/book/highlight-*.js "$out/highlight.js" 2>/dev/null || cp target/book/highlight.js "$out/highlight.js"
echo "playground built in $out ($(du -k "$out/vanta_playground.wasm" | cut -f1) KB compiler)"
