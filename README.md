# Mahku Docs

A native desktop app for viewing documents, written in Rust with [iced](https://iced.rs).

- **Markdown** opens in a split view: editor on the left, live preview on the right.
- **PDF** opens read-only in a page viewer rendered with [PDFium](https://pdfium.googlesource.com/pdfium/).
- Windowed or fullscreen.

Runs on Linux, macOS and Windows. Developed and tested first on Ubuntu (Wayland/GNOME).

## Features

- Open Markdown and PDF files from the command line or with Ctrl+O (native file
  dialog; on Linux it uses the XDG desktop portal). Other files show a placeholder.
- Editor and preview side by side with a draggable divider, or either one alone.
- The preview re-renders on every keystroke: CommonMark plus GFM tables,
  strikethrough and task lists; fenced code blocks are syntax highlighted.
- Links in the preview open in the system browser (relative links open the file with
  its default program).
- New, Save and Save As. Unsaved changes show as `*` in the window title and
  "Modified" in the toolbar. New, Open and closing the window ask before discarding
  unsaved changes (save, discard or cancel).
- Files are saved byte for byte: line endings (`\n`, `\r\n`, `\r`), a byte-order mark
  and the presence or absence of a final newline are kept. New lines typed with Enter
  are `\n`. Files must be UTF-8; anything else is refused with an error rather than
  converted.
- File errors (missing file, permission denied, invalid UTF-8) show in an error bar.

PDF viewer:

- Pages scroll continuously, top to bottom. The toolbar shows "Page N of M" (the page
  at the top of the view), Previous / Next, the zoom level, zoom out / zoom in, and
  Fit width. New and Open work as usual; PDFs cannot be edited or saved.
- Zoom steps from 25% to 500%. Fit width (the default) sizes the widest page to the
  window and follows window resizes. Zooming keeps your place on the current page.
- Pages render in the background, only around what is on screen, at the screen's scale
  factor so text stays sharp on high-DPI displays. Rendered pages are cached up to
  256 MiB; very large pages are rendered at no more than 4096 x 4096 pixels and scaled.
- A missing, damaged or non-PDF file shows an error in the viewer. Password-protected
  PDFs are not supported yet and say so. If PDFium itself cannot be loaded, the viewer
  says how to get it (see [PDF support](#pdf-support)).

Preview limitations (iced's Markdown widget): images show their alt text only, raw
HTML is dropped (inline HTML keeps its text), footnotes and bare `www.` autolinks are
not supported, in-page `#anchor` links do nothing, and indented code blocks inside
lists or quotes do not render as code (top-level ones do).

## Build and run

You need a recent stable Rust toolchain (edition 2024).

```sh
scripts/fetch-pdfium.sh              # PDFium for the PDF viewer (see PDF support)
cargo build --release
cp vendor/pdfium/lib/libpdfium.so target/release/   # release builds look next to the binary
target/release/mahku                 # empty window
target/release/mahku notes.md        # open a Markdown file
target/release/mahku --fullscreen paper.pdf
```

The `cp` line is for Linux; on macOS copy `vendor/pdfium/lib/libpdfium.dylib`, on Windows
`vendor/pdfium/bin/pdfium.dll`. Debug builds (`cargo run`) find `vendor/pdfium/` on their
own.

## Usage

```text
Usage: mahku [OPTIONS] [FILE]

Arguments:
  [FILE]  Markdown (.md) or PDF (.pdf) document to open

Options:
  -f, --fullscreen  Start in fullscreen mode
  -h, --help        Print help
  -V, --version     Print version
```

Markdown extensions recognized: `.md`, `.markdown`, `.mdown`, `.mkd`, `.mkdn`.

| Key | Action |
|-----|--------|
| Ctrl+N | New Markdown document |
| Ctrl+O | Open a file |
| Ctrl+S | Save |
| Ctrl+Shift+S | Save As |
| Ctrl+E | Cycle view: split, editor only, preview only |
| Page Down / Page Up | Next / previous PDF page |
| Home / End | First / last PDF page |
| Ctrl+= (or Ctrl++) | Zoom the PDF in |
| Ctrl+- | Zoom the PDF out |
| Ctrl+0 | Fit the PDF page width to the window |
| F11 | Toggle fullscreen (also while typing in the editor) |
| Esc | Leave fullscreen, or cancel the unsaved-changes prompt |

On macOS, use Cmd instead of Ctrl.

## PDF support

PDFs are rendered with PDFium, Google's PDF library (also used by Chromium). It is not
compiled into Mahku Docs: the app loads the shared library (`libpdfium.so`,
`libpdfium.dylib` or `pdfium.dll`) at runtime, the first time you open a PDF. Markdown
works without it.

Get it with the fetch script, which downloads a prebuilt library from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) (the release is
pinned in the script and its SHA-256 is checked) into `vendor/pdfium/`:

```sh
scripts/fetch-pdfium.sh            # Linux x64, macOS arm64/x64, Windows x64 (Git Bash)
```

`vendor/` is gitignored. The app looks for the library in this order and uses the first
one that loads:

1. `MAHKU_PDFIUM_LIB`: the path of the library file, or of a directory containing it.
2. The directory of the `mahku` executable. Put the library here when you install or
   ship a release build, e.g. `cp vendor/pdfium/lib/libpdfium.so target/release/`.
3. `vendor/pdfium/` in the source tree (debug builds only), where the script puts it.
4. The system library search path (`LD_LIBRARY_PATH`, `DYLD_LIBRARY_PATH`, `PATH`, ...).

If none loads, opening a PDF shows an error that lists every location tried.

Shipping PDFium with a build: the library is licensed separately from Mahku Docs
(BSD-style, see `vendor/pdfium/LICENSE` and the third-party notices in
`vendor/pdfium/licenses/`, which include FreeType, ICU, libjpeg-turbo, libpng, zlib,
OpenJPEG, Little CMS and Abseil). Include those files next to the library.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/coverage.sh      # fails under 95% line coverage
```

Tests run headless; no display server is needed. The PDF rendering tests need PDFium:
run `scripts/fetch-pdfium.sh` once first. See [CONTRIBUTING.md](CONTRIBUTING.md) for the
code layout and the coverage rules.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.
