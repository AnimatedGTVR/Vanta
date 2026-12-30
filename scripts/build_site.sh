#!/usr/bin/env bash
# Builds the Vanta website into target/book:
#   - the documentation book (mdBook, from docs/)
#   - the standard library API reference (vanta doc --std) at target/book/std
#   - the playground at target/book/playground (scripts/build_playground.sh),
#     with its C compiler (scripts/build_wcc.sh: needs make and llvm-ar)
# Usage: scripts/build_site.sh   (needs mdbook on PATH, and the
#        wasm32-unknown-unknown Rust target for the playground)
set -euo pipefail
cd "$(dirname "$0")/.."

# The vanta binary: $VANTA, else a release build (built here if missing).
vanta="${VANTA:-target/release/vanta}"
if [ ! -x "$vanta" ]; then
    cargo build --release --quiet
    vanta=target/release/vanta
fi

mdbook build

out=target/book/std
rm -rf "$out"
"$vanta" --color=never doc --std --out "$out" >/dev/null

# Match the website: a link back to it, and the brand colour for links.
for f in "$out"/*.html; do
    sed -i 's|<header><b>VANTA</b> &nbsp;<a href="index.html">Documentation</a></header>|<header><a class="site" href="../index.html"><b>VANTA</b></a> \&nbsp;<a href="index.html">Standard library</a> \&nbsp;<a href="../tour.html">Tour</a> \&nbsp;<a href="../syntax.html">Cheat sheet</a></header>|' "$f"
done
cat >> "$out/style.css" <<'CSS'
a{color:#d44c00}header a{margin-right:4px}a.site{color:inherit;text-decoration:none}header{border-bottom:3px solid #f25a00}
@media (prefers-color-scheme:dark){a{color:#ff8a3d}a.site{color:inherit}}
CSS
scripts/build_playground.sh
scripts/build_wcc.sh

echo "website built in target/book"
