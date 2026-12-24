#!/bin/sh
# Installs the Vanta toolchain on Linux (x86-64).
#
# From an extracted release archive:
#     ./install.sh
# Or download a release, verify its SHA-256 checksum and install it:
#     curl -fsSL https://raw.githubusercontent.com/AnimatedGTVR/Vanta/main/scripts/install.sh | sh
#
# Options (environment variables):
#     VANTA_VERSION   release to download (default: 0.1.0)
#     VANTA_PREFIX    install directory (default: ~/.local/share/vanta)
#     VANTA_BIN_DIR   where the `vanta` link goes (default: ~/.local/bin)
#
# The script installs files only; it never edits shell profiles and runs no
# code from the archive.
set -eu

version="${VANTA_VERSION:-0.1.0}"
prefix="${VANTA_PREFIX:-$HOME/.local/share/vanta}"
bin_dir="${VANTA_BIN_DIR:-$HOME/.local/bin}"
repo="https://github.com/AnimatedGTVR/Vanta"

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target="x86_64-linux" ;;
    *) die "no prebuilt toolchain for $(uname -s) $(uname -m); build from source (see docs/install.md)" ;;
esac

here="$(cd "$(dirname "$0")" && pwd)"
cleanup=""
if [ -x "$here/bin/vanta" ] && [ -d "$here/stdlib" ]; then
    src="$here"
else
    command -v curl > /dev/null || die "curl is required to download Vanta"
    command -v sha256sum > /dev/null || die "sha256sum is required to verify the download"
    tmp="$(mktemp -d)"
    cleanup="$tmp"
    trap 'rm -rf "$cleanup"' EXIT
    archive="vanta-$version-$target.tar.gz"
    say "Downloading Vanta $version for $target"
    curl -fsSL --retry 3 -o "$tmp/$archive" "$repo/releases/download/v$version/$archive"
    curl -fsSL --retry 3 -o "$tmp/SHA256SUMS" "$repo/releases/download/v$version/SHA256SUMS"
    (cd "$tmp" && grep " $archive\$" SHA256SUMS | sha256sum -c - > /dev/null) || die "checksum verification failed for $archive"
    say "Checksum verified"
    tar -xzf "$tmp/$archive" -C "$tmp"
    src="$tmp/vanta-$version-$target"
fi

say "Installing to $prefix"
rm -rf "$prefix.new"
mkdir -p "$prefix.new"
cp -R "$src"/. "$prefix.new"/
rm -rf "$prefix"
mv "$prefix.new" "$prefix"
mkdir -p "$bin_dir"
ln -sf "$prefix/bin/vanta" "$bin_dir/vanta"

"$prefix/bin/vanta" version
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) say "Add $bin_dir to your PATH to use \`vanta\` from any directory." ;;
esac
command -v cc > /dev/null || command -v gcc > /dev/null || command -v clang > /dev/null ||
    say "Vanta needs a C compiler: install gcc or clang (for example \`sudo apt install gcc\`)."
say "Done. Try: vanta new hello && cd hello && vanta run"
