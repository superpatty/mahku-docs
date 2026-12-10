#!/usr/bin/env bash
# Downloads a prebuilt PDFium library for this platform into vendor/pdfium/.
#
# Mahku Docs renders PDFs with PDFium, loaded at runtime (see "PDF support" in
# README.md). This script fetches the build published by
# https://github.com/bblanchon/pdfium-binaries for the pinned release below,
# checks its SHA-256 and unpacks it, keeping the archive's layout:
#
#   vendor/pdfium/lib/libpdfium.so      Linux
#   vendor/pdfium/lib/libpdfium.dylib   macOS
#   vendor/pdfium/bin/pdfium.dll        Windows
#   vendor/pdfium/LICENSE, licenses/    PDFium's license and third-party notices
#
# Debug builds of mahku find the library there on their own. vendor/ is
# gitignored; never commit the library.
#
# Supported: Linux x64, macOS arm64 and x64, Windows x64 (Git Bash, as on
# GitHub Actions runners). Needs curl, tar, and sha256sum or shasum.
#
# Usage: scripts/fetch-pdfium.sh [--force]
#   --force   download again even if the pinned release is already installed
#
# Environment:
#   MAHKU_PDFIUM_DIR   install directory (default: vendor/pdfium in the repo)
set -euo pipefail

# The pdfium-binaries release. Keep it in step with the `pdfium_*` feature of
# pdfium-render in Cargo.toml (chromium/8179 <-> pdfium_8179).
PDFIUM_TAG="chromium/8179"

# SHA-256 of each release asset, from the release's asset digests on GitHub
# (`gh api repos/bblanchon/pdfium-binaries/releases/tags/chromium/8179`).
# Update these together with PDFIUM_TAG.
checksum() {
    case "$1" in
        pdfium-linux-x64.tgz) echo "b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b" ;;
        pdfium-mac-arm64.tgz) echo "44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46" ;;
        pdfium-mac-x64.tgz) echo "b29bbfe37efcad5b443fa3556c0485ec96fc1992d5b19d84df49d48fbed1d0d2" ;;
        pdfium-win-x64.tgz) echo "836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6" ;;
        *) return 1 ;;
    esac
}

die() {
    echo "fetch-pdfium: $*" >&2
    exit 1
}

force=false
for arg in "$@"; do
    case "$arg" in
        --force) force=true ;;
        -h | --help)
            sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0"
            exit 0
            ;;
        *) die "unknown argument '$arg' (try --help)" ;;
    esac
done

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
dest="${MAHKU_PDFIUM_DIR:-$repo_root/vendor/pdfium}"

os="$(uname -s)"
arch="$(uname -m)"
case "$os/$arch" in
    Linux/x86_64 | Linux/amd64) asset="pdfium-linux-x64.tgz" library="lib/libpdfium.so" ;;
    Darwin/arm64 | Darwin/aarch64) asset="pdfium-mac-arm64.tgz" library="lib/libpdfium.dylib" ;;
    Darwin/x86_64) asset="pdfium-mac-x64.tgz" library="lib/libpdfium.dylib" ;;
    MINGW*/x86_64 | MSYS*/x86_64 | CYGWIN*/x86_64) asset="pdfium-win-x64.tgz" library="bin/pdfium.dll" ;;
    *) die "no prebuilt PDFium is pinned for $os/$arch; get one from https://github.com/bblanchon/pdfium-binaries/releases and set MAHKU_PDFIUM_LIB to its path" ;;
esac
expected="$(checksum "$asset")"
marker="$dest/.mahku-pdfium"
stamp="$PDFIUM_TAG $asset"

if ! $force && [ -f "$dest/$library" ] && [ "$(cat "$marker" 2>/dev/null)" = "$stamp" ]; then
    echo "PDFium $PDFIUM_TAG is already installed: $dest/$library"
    exit 0
fi

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    die "need sha256sum or shasum to verify the download"
fi
command -v curl >/dev/null 2>&1 || die "need curl to download PDFium"
command -v tar >/dev/null 2>&1 || die "need tar to unpack PDFium"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

url="https://github.com/bblanchon/pdfium-binaries/releases/download/$PDFIUM_TAG/$asset"
echo "Downloading $url"
curl --fail --silent --show-error --location --retry 3 --output "$work/$asset" "$url"

actual="$(sha256 "$work/$asset")"
if [ "$actual" != "$expected" ]; then
    die "checksum mismatch for $asset: expected $expected, got $actual"
fi

mkdir "$work/unpacked"
tar -xzf "$work/$asset" -C "$work/unpacked"
[ -f "$work/unpacked/$library" ] || die "$asset does not contain $library"

rm -rf "$dest"
mkdir -p "$(dirname "$dest")"
mv "$work/unpacked" "$dest"
echo "$stamp" >"$marker"
echo "Installed PDFium $PDFIUM_TAG: $dest/$library"
