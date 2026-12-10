# Mahku Docs

A native desktop app for viewing documents, written in Rust with [iced](https://iced.rs).

- **Markdown** opens in a split view: editor on the left, live preview on the right.
- **PDF** opens read-only (viewer not implemented yet; a placeholder names the file).
- Windowed or fullscreen.

Runs on Linux, macOS and Windows. Developed and tested first on Ubuntu (Wayland/GNOME).

## Features

- Open Markdown from the command line or with Ctrl+O (native file dialog; on Linux it
  uses the XDG desktop portal). PDFs and other files can be picked too and show a
  placeholder.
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

Preview limitations (iced's Markdown widget): images show their alt text only, raw
HTML is dropped (inline HTML keeps its text), footnotes and bare `www.` autolinks are
not supported, in-page `#anchor` links do nothing, and indented code blocks inside
lists or quotes do not render as code (top-level ones do).

## Build and run

You need a recent stable Rust toolchain (edition 2024).

```sh
cargo build --release
target/release/mahku                 # empty window
target/release/mahku notes.md        # open a Markdown file
target/release/mahku --fullscreen paper.pdf
```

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
| F11 | Toggle fullscreen (also while typing in the editor) |
| Esc | Leave fullscreen, or cancel the unsaved-changes prompt |

On macOS, use Cmd instead of Ctrl.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/coverage.sh      # fails under 95% line coverage
```

Tests run headless; no display server is needed. See [CONTRIBUTING.md](CONTRIBUTING.md)
for the code layout and the coverage rules.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.
