# Mahku Docs

A native desktop app for viewing documents, written in Rust with [iced](https://iced.rs).

- **Markdown** opens in a split view: editor on the left, live preview on the right.
- **PDF** opens read-only.
- Windowed or fullscreen.

Status: early scaffold. The app shell, command line and fullscreen handling work. The
Markdown editor/preview and the PDF viewer are not implemented yet; opening a file shows
which viewer it will use.

Runs on Linux, macOS and Windows. Developed and tested first on Ubuntu (Wayland/GNOME).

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
| F11 | Toggle fullscreen |
| Esc | Leave fullscreen |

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
