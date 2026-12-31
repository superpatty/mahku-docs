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
# Before it builds or installs anything, it checks for everything it needs
# and lists all that is missing at once, with the command that installs it on
# Debian/Ubuntu, Fedora, Arch or openSUSE:
#
#   - to build: cargo and rustc 1.85 or newer (edition 2024), and a C
#     compiler that can link a program (`cc`; Rust links with it);
#   - to download PDFium, when vendor/pdfium/ does not have it yet: Linux
#     x86_64, curl, tar, and sha256sum or shasum;
#   - with --no-build: target/release/mahku and PDFium, already there;
#   - always: the files it installs from the checkout (assets/linux/, docs).
#
# It refuses to run as root (for example under sudo): sudo drops ~/.cargo/bin
# from PATH and points HOME at /root, so the build would not find rustup's
# cargo and the app would land in /root/.local. Only the system packages it
# lists as missing need sudo, and it prints that command.
#
# Uninstalling removes exactly the files listed first. It does not touch the hot-exit
# state directory ($XDG_STATE_HOME/mahku-docs/, by default
# ~/.local/state/mahku-docs/), which may hold unsaved work.
#
# Usage: scripts/install-linux.sh [--prefix DIR] [--no-build] [--check] [--uninstall]
#   --prefix DIR   install under DIR instead of ~/.local
#   --no-build     install the existing target/release/mahku as is
#   --check        only check the prerequisites (for the same options), then exit
#   --uninstall    remove an installation from PREFIX
set -euo pipefail

die() {
    echo "install-linux: $*" >&2
    exit 1
}

prefix="${HOME:?HOME is not set}/.local"
build=true
check_only=false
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
        --check) check_only=true ;;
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
if [ "$(id -u)" -eq 0 ]; then
    if [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != root ]; then
        die "do not run this with sudo: it installs for your own user, under ~/.local.
  Under sudo it cannot find rustup's cargo and would install into /root instead.
  Run it as $SUDO_USER: scripts/install-linux.sh"
    fi
    die "do not run this as root: it installs for the current user, under ~/.local.
  Run it as the user who will use Mahku Docs."
fi
if $check_only && $uninstall; then
    die "--check checks an install; uninstalling needs nothing"
fi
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

# Files installed from the checkout, besides the binary and PDFium.
asset_files=("assets/linux/$app_id.desktop" "assets/linux/$app_id.svg" "assets/linux/$app_id.png")
doc_files=(README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.md
    docs/licenses/rust-crates.txt docs/licenses/syntax-definitions.md)

# The oldest Rust that builds edition 2024 crates.
min_rust_major=1
min_rust_minor=85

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

have() {
    command -v "$1" >/dev/null 2>&1
}

# What is missing, one entry per line, and the packages (by generic name:
# cc, curl, tar, coreutils) that provide it.
missing=()
packages=()
need() {
    missing+=("$1")
    if [ $# -ge 2 ]; then
        packages+=("$2")
    fi
}

# Succeeds if `cc` compiles and links a C program: a compiler without the C
# library's development files (crt1.o, libc.so) fails at Rust's link step.
cc_links() {
    local dir status=0
    dir="$(mktemp -d)" || return 1
    printf 'int main(void) { return 0; }\n' >"$dir/check.c"
    cc "$dir/check.c" -o "$dir/check" >/dev/null 2>&1 || status=1
    rm -rf "$dir"
    return "$status"
}

check_rust() {
    local version
    if ! have cargo; then
        if [ -x "$HOME/.cargo/bin/cargo" ]; then
            need "cargo is in ~/.cargo/bin, which is not on PATH (run: . \"\$HOME/.cargo/env\")"
        else
            need "cargo and rustc, the Rust toolchain (install it with rustup: https://rustup.rs)"
        fi
        return
    fi
    if ! version="$(rustc --version 2>/dev/null)"; then
        need "a working rustc: 'rustc --version' fails (with rustup: rustup default stable)"
        return
    fi
    if [[ "$version" =~ ^rustc\ ([0-9]+)\.([0-9]+) ]]; then
        local major="${BASH_REMATCH[1]}" minor="${BASH_REMATCH[2]}"
        if [ "$major" -lt "$min_rust_major" ] ||
            { [ "$major" -eq "$min_rust_major" ] && [ "$minor" -lt "$min_rust_minor" ]; }; then
            need "Rust $min_rust_major.$min_rust_minor or newer, found $version (with rustup: rustup update stable)"
        fi
    fi
}

# Checks everything the install needs and stops, listing all of it, if
# anything is missing. Nothing has been built or written yet.
check_prerequisites() {
    local tool file
    for tool in install cp chmod mv rm mkdir mktemp; do
        have "$tool" || need "$tool" coreutils
    done

    if $build; then
        check_rust
        if ! have cc; then
            need "cc, a C compiler and linker (Rust links with it)" cc
        elif ! cc_links; then
            need "a C toolchain that links: cc is installed but cannot link a test program (are the C library's development files missing?)" cc
        fi

        # scripts/fetch-pdfium.sh runs on every build; it downloads only if
        # the pinned release is not there yet.
        case "$(uname -m)" in
            x86_64 | amd64) ;;
            *) need "Linux x86_64: PDFium is pinned for no other platform, and this is $(uname -m)" ;;
        esac
        if [ ! -f "$pdfium_dir/lib/libpdfium.so" ]; then
            have curl || need "curl, to download PDFium" curl
            have tar || need "tar, to unpack PDFium" tar
            have sha256sum || have shasum || need "sha256sum or shasum, to verify PDFium" coreutils
        fi
    else
        [ -x target/release/mahku ] ||
            need "target/release/mahku (--no-build installs an existing build; run without it to build one)"
        [ -f "$pdfium_dir/lib/libpdfium.so" ] ||
            need "PDFium in $pdfium_dir (run scripts/fetch-pdfium.sh)"
    fi
    if [ -f "$pdfium_dir/lib/libpdfium.so" ]; then
        [ -f "$pdfium_dir/LICENSE" ] && [ -d "$pdfium_dir/licenses" ] ||
            need "PDFium's LICENSE and licenses/ in $pdfium_dir (run scripts/fetch-pdfium.sh --force)"
    fi

    for file in "${asset_files[@]}" "${doc_files[@]}"; do
        [ -f "$file" ] || need "$file, from the checkout (is it complete?)"
    done

    if [ ${#missing[@]} -gt 0 ]; then
        {
            echo "install-linux: missing prerequisites, so nothing was built or installed:"
            printf '  - %s\n' "${missing[@]}"
            install_hint
        } >&2
        exit 1
    fi
}

# Prints the command that installs the missing system packages, for the
# distributions it knows (from /etc/os-release, read but not sourced).
install_hint() {
    [ ${#packages[@]} -gt 0 ] && [ -r /etc/os-release ] || return 0
    local ids manager="" names=() package name
    ids=" $(sed -n 's/^ID\(_LIKE\)\{0,1\}=//p' /etc/os-release | tr -d '"' | tr '\n' ' ') "
    case "$ids" in
        *" debian "* | *" ubuntu "*) manager="sudo apt install" ;;
        *" fedora "* | *" rhel "* | *" centos "*) manager="sudo dnf install" ;;
        *" arch "*) manager="sudo pacman -S --needed" ;;
        *" suse "* | *" opensuse "*) manager="sudo zypper install" ;;
        *) return 0 ;;
    esac
    for package in "${packages[@]}"; do
        case "$package/$manager" in
            cc/*apt*) name=build-essential ;;
            cc/*pacman*) name=base-devel ;;
            cc/*) name=gcc ;;
            *) name="$package" ;;
        esac
        case " ${names[*]} " in
            *" $name "*) ;;
            *) names+=("$name") ;;
        esac
    done
    echo "Install the system packages with:"
    echo "  $manager ${names[*]}"
}

check_prerequisites
if $check_only; then
    echo "All prerequisites are there; scripts/install-linux.sh can run."
    exit 0
fi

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

install -Dm644 "assets/linux/$app_id.svg" "$svg_icon"
install -Dm644 "assets/linux/$app_id.png" "$png_icon"

rm -rf "$doc_dir"
for file in "${doc_files[@]}"; do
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
