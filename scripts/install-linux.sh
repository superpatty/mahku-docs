#!/usr/bin/env bash
# Installs Mahku Docs for the current user on Linux, without sudo.
#
# Builds a release binary (unless --no-build) and installs, under PREFIX
# (default ~/.local):
#
#   bin/mahku                                      the app
#   lib/mahku-docs/libpdfium.so                    PDFium, found there by mahku
#   lib/mahku-docs/LICENSE, licenses/, VERSION     PDFium's license and notices
#   share/applications/mahku-docs.desktop          launcher, .md/.pdf handler
#   share/icons/hicolor/scalable/apps/mahku-docs.svg
#   share/icons/hicolor/256x256/apps/mahku-docs.png
#   share/doc/mahku-docs/                          README, CHANGELOG, licenses,
#                                                  third-party notices (docs/)
#
# PDFium comes from vendor/pdfium/, which scripts/fetch-pdfium.sh fills (this
# script runs it; it downloads only if the pinned release is missing).
#
# Re-running it upgrades an installation in place: it prints the version it
# replaces and the version it installs (as `mahku --version` reports them).
#
# Uninstalling removes exactly those files. It does not touch the hot-exit
# state directory ($XDG_STATE_HOME/mahku-docs/, by default
# ~/.local/state/mahku-docs/), which may hold unsaved work.
#
# Usage: scripts/install-linux.sh [--prefix DIR] [--no-build] [--uninstall]
#   --prefix DIR   install under DIR instead of ~/.local
#   --no-build     install the existing target/release/mahku as is
#   --uninstall    remove an installation from PREFIX
set -euo pipefail

die() {
    echo "install-linux: $*" >&2
    exit 1
}

prefix="${HOME:?HOME is not set}/.local"
build=true
uninstall=false
while [ $# -gt 0 ]; do
    case "$1" in
        --prefix)
            [ $# -ge 2 ] || die "--prefix needs a directory"
            prefix="$2"
            shift
            ;;
        --prefix=*) prefix="${1#--prefix=}" ;;
        --no-build) build=false ;;
        --uninstall) uninstall=true ;;
        -h | --help)
            sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0"
            exit 0
            ;;
        *) die "unknown argument '$1' (try --help)" ;;
    esac
    shift
done

[ "$(uname -s)" = Linux ] || die "this script installs on Linux only"
[ -n "$prefix" ] || die "--prefix must not be empty"
case "$prefix" in
    /*) ;;
    *) prefix="$PWD/$prefix" ;;
esac
# The desktop entry's Exec line cannot carry these characters unescaped.
case "$prefix" in
    *[\"\`\$\\%]*) die "the prefix must not contain \" \` \$ \\ or %: $prefix" ;;
esac

app_id="mahku-docs"
bin="$prefix/bin/mahku"
lib_dir="$prefix/lib/$app_id"
apps_dir="$prefix/share/applications"
desktop="$apps_dir/$app_id.desktop"
icons_dir="$prefix/share/icons/hicolor"
svg_icon="$icons_dir/scalable/apps/$app_id.svg"
png_icon="$icons_dir/256x256/apps/$app_id.png"
doc_dir="$prefix/share/doc/$app_id"

# Prints what the mahku binary $1 says its version is, or "unknown" if it
# does not run (a broken or foreign file). `--version` exits before any
# window opens and does not touch the hot-exit state.
version_of() {
    local output=""
    if command -v timeout >/dev/null 2>&1; then
        output="$(timeout 10 "$1" --version 2>/dev/null)" || output=""
    else
        output="$("$1" --version 2>/dev/null)" || output=""
    fi
    output="${output%%$'\n'*}"
    if [ -n "$output" ]; then
        printf '%s\n' "$output"
    else
        echo "unknown ($1 --version failed)"
    fi
}

# Refreshes the desktop's caches, where the tools exist.
refresh_caches() {
    if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$apps_dir" ]; then
        update-desktop-database -q "$apps_dir" || true
    fi
    # Only update an icon cache that already exists: a new cache that later
    # installers do not update would hide their icons.
    if [ -f "$icons_dir/icon-theme.cache" ]; then
        for tool in gtk-update-icon-cache gtk4-update-icon-cache; do
            if command -v "$tool" >/dev/null 2>&1; then
                "$tool" -q -f -t "$icons_dir" || true
                break
            fi
        done
    fi
}

if $uninstall; then
    for file in "$bin" "$desktop" "$svg_icon" "$png_icon"; do
        if [ -e "$file" ]; then
            rm -f "$file"
            echo "removed $file"
        fi
    done
    for dir in "$lib_dir" "$doc_dir"; do
        if [ -d "$dir" ]; then
            rm -rf "$dir"
            echo "removed $dir/"
        fi
    done
    refresh_caches
    echo "Mahku Docs is uninstalled from $prefix."
    echo "Unsaved work kept by hot exit, if any, is still in ${XDG_STATE_HOME:-$HOME/.local/state}/$app_id/."
    exit 0
fi

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo_root"
pdfium_dir="${MAHKU_PDFIUM_DIR:-$repo_root/vendor/pdfium}"

if $build; then
    scripts/fetch-pdfium.sh
    cargo build --release --locked
fi
[ -x target/release/mahku ] || die "target/release/mahku is missing; run without --no-build"
[ -f "$pdfium_dir/lib/libpdfium.so" ] ||
    die "PDFium is missing from $pdfium_dir; run scripts/fetch-pdfium.sh"

# Re-running the script is the upgrade path: say what is being replaced.
if [ -e "$bin" ]; then
    echo "Replacing: $(version_of "$bin")"
fi

install -Dm755 target/release/mahku "$bin"

rm -rf "$lib_dir"
install -Dm644 "$pdfium_dir/lib/libpdfium.so" "$lib_dir/libpdfium.so"
install -Dm644 "$pdfium_dir/LICENSE" "$lib_dir/LICENSE"
[ ! -f "$pdfium_dir/VERSION" ] || install -Dm644 "$pdfium_dir/VERSION" "$lib_dir/VERSION"
mkdir -p "$lib_dir/licenses"
cp -R "$pdfium_dir/licenses/." "$lib_dir/licenses/"
chmod -R u=rwX,go=rX "$lib_dir/licenses"

# Launch the installed binary by its full path: ~/.local/bin is not on the
# desktop session's PATH until the next login after it is created.
mkdir -p "$apps_dir"
while IFS= read -r line; do
    case "$line" in
        "Exec=mahku "*) printf 'Exec="%s" %s\n' "$bin" "${line#Exec=mahku }" ;;
        "TryExec=mahku") printf 'TryExec=%s\n' "$bin" ;;
        *) printf '%s\n' "$line" ;;
    esac
done <"assets/linux/$app_id.desktop" >"$desktop.tmp"
chmod 644 "$desktop.tmp"
mv "$desktop.tmp" "$desktop"

install -Dm644 assets/linux/$app_id.svg "$svg_icon"
install -Dm644 assets/linux/$app_id.png "$png_icon"

rm -rf "$doc_dir"
for file in README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.md \
    docs/licenses/rust-crates.txt docs/licenses/syntax-definitions.md; do
    install -Dm644 "$file" "$doc_dir/$file"
done

refresh_caches

echo "Installed: $(version_of "$bin")"
echo "Installed Mahku Docs to $prefix:"
echo "  $bin"
echo "  $lib_dir/libpdfium.so"
echo "  $desktop"
case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) echo "Note: $prefix/bin is not on your PATH; the launcher works anyway." ;;
esac
